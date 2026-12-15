//! Desktop HTTP and Relay transports share a process-local proxy configuration.
use std::env;

#[derive(Default)]
struct Settings {
    http: Option<String>,
    https: Option<String>,
    exceptions: String,
    auto: bool,
}

pub fn init_engine_network() {
    let settings = platform::settings();
    let read = |name: &str| env::var(name).ok();
    let (http, https, bypass) = snapshot(&settings, read);
    if settings.auto {
        gcode_network::set_resolver(platform::resolve);
    }
    #[cfg(windows)]
    prime_download_pool(https.as_deref(), &bypass, &settings.exceptions);
    configure_transports(http, https, bypass, &settings.exceptions);
}

pub(crate) fn configure_transports(
    http: Option<String>,
    https: Option<String>,
    bypass: String,
    exceptions: &str,
) {
    gcode_network::configure_with_system_bypass(http, https, bypass, exceptions);
    gcode_relay_host::set_proxy_resolver(gcode_network::proxy_for);
}

#[cfg(windows)]
fn prime_download_pool(https: Option<&str>, bypass: &str, exceptions: &str) {
    struct Restore(&'static str, Option<std::ffi::OsString>);
    impl Restore {
        fn set(key: &'static str, value: &str) -> Self {
            let previous = Self(key, env::var_os(key));
            // NSH builds the Windows ureq pool once, before desktop workers start.
            unsafe { env::set_var(key, value) };
            previous
        }
    }
    impl Drop for Restore {
        fn drop(&mut self) {
            unsafe {
                match &self.1 {
                    Some(value) => env::set_var(self.0, value),
                    None => env::remove_var(self.0),
                }
            }
        }
    }
    // ureq checks ALL_PROXY first and has one proxy for both protocols.
    let _proxy = https.map(|url| Restore::set("ALL_PROXY", url));
    // ureq 3.5 accepts host prefixes, not IPv4 or IPv6 CIDR entries.
    let mut local = format!(
        "{bypass},.localhost,127.*,10.*,192.168.*,169.254.*,[fc*,[fd*,[fe8*,[fe9*,[fea*,[feb*"
    );
    for subnet in 16..=31 {
        local.push_str(&format!(",172.{subnet}.*"));
    }
    for rule in exceptions.split(|c: char| c == ';' || c == ',' || c.is_ascii_whitespace()) {
        if !rule.is_empty() && !rule.eq_ignore_ascii_case("<-loopback>") {
            local.push(',');
            local.push_str(rule);
        }
    }
    let _bypass = Restore::set("NO_PROXY", &local);
    let _ = nsh_engine::net::network();
}

fn snapshot(
    settings: &Settings,
    read: impl Fn(&str) -> Option<String>,
) -> (Option<String>, Option<String>, String) {
    let select = |system: &Option<String>, upper, lower| {
        system.clone().or_else(|| {
            [upper, lower, "ALL_PROXY", "all_proxy"]
                .into_iter()
                .filter_map(&read)
                .find_map(|raw| endpoint(&raw, "http", true))
        })
    };
    let mut hosts = vec![
        "localhost",
        "127.0.0.0/8",
        "127.0.0.1",
        "[::1]",
        "::1",
        "10.0.0.0/8",
        "172.16.0.0/12",
        "192.168.0.0/16",
        "169.254.0.0/16",
        "fc00::/7",
        "fe80::/10",
        ".local",
    ];
    let upper = read("NO_PROXY").unwrap_or_default();
    let lower = read("no_proxy").unwrap_or_default();
    for entry in [&upper, &lower]
        .into_iter()
        .flat_map(|s| s.split(|c: char| c == ';' || c == ',' || c.is_ascii_whitespace()))
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("<-loopback>"))
    {
        if !hosts.contains(&entry) {
            hosts.push(entry);
        }
    }
    (
        select(&settings.http, "HTTP_PROXY", "http_proxy"),
        select(&settings.https, "HTTPS_PROXY", "https_proxy"),
        hosts.join(","),
    )
}

fn endpoint(server: &str, protocol: &str, allow_auth: bool) -> Option<String> {
    let server = server.trim();
    let raw = if server.contains("://") {
        server.to_owned()
    } else {
        format!("{protocol}://{server}")
    };
    let mut url = url::Url::parse(&raw).ok()?;
    if url.scheme() == "socks" {
        url.set_scheme("socks5").ok()?;
    }
    if !matches!(url.scheme(), "http" | "https" | "socks5" | "socks5h")
        || !url.has_host()
        || url.port() == Some(0)
        || (!allow_auth && (!url.username().is_empty() || url.password().is_some()))
        || !matches!(url.path(), "/" | "")
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    Some(url[..url::Position::AfterPort].to_owned())
}

#[cfg(any(windows, test))]
fn windows_server(list: &str, scheme: &str) -> Option<String> {
    let mut all = None;
    let mut socks = None;
    for entry in list
        .split(|c: char| c == ';' || c.is_ascii_whitespace())
        .filter(|s| !s.is_empty())
    {
        match entry.split_once('=') {
            Some((name, server)) if name.eq_ignore_ascii_case(scheme) => {
                if let Some(proxy) = endpoint(server, "http", false) {
                    return Some(proxy);
                }
            }
            Some((name, server)) if name.eq_ignore_ascii_case("socks") && socks.is_none() => {
                socks = endpoint(server, "socks5", false)
            }
            None if all.is_none() => all = endpoint(entry, "http", false),
            _ => {}
        }
    }
    all.or(socks)
}

#[cfg(any(windows, test))]
fn windows_pac_answer(target: &url::Url, access: u32, list: &str, bypass: &str) -> String {
    if access != 3 || gcode_network::system_bypassed(target.host_str().unwrap_or_default(), bypass)
    {
        return String::new();
    }
    windows_server(list, target.scheme()).unwrap_or_default()
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::{ffi::c_void, ptr::null, sync::OnceLock};
    type Handle = *mut c_void;
    struct Auto {
        detect: bool,
        script: Vec<u16>,
    }
    static AUTO: OnceLock<Auto> = OnceLock::new();

    #[repr(C)]
    #[derive(Default)]
    struct Config {
        auto_detect: i32,
        script: *mut u16,
        proxy: *mut u16,
        bypass: *mut u16,
    }
    #[repr(C)]
    #[derive(Default)]
    struct Options {
        flags: u32,
        detect_flags: u32,
        script: *const u16,
        reserved: Handle,
        reserved_flags: u32,
        auto_login: i32,
    }
    #[repr(C)]
    #[derive(Default)]
    struct Info {
        access: u32,
        proxy: *mut u16,
        bypass: *mut u16,
    }
    #[link(name = "winhttp")]
    unsafe extern "system" {
        fn WinHttpGetIEProxyConfigForCurrentUser(config: *mut Config) -> i32;
        fn WinHttpOpen(
            agent: *const u16,
            access: u32,
            proxy: *const u16,
            bypass: *const u16,
            flags: u32,
        ) -> Handle;
        fn WinHttpSetTimeouts(
            handle: Handle,
            resolve: i32,
            connect: i32,
            send: i32,
            receive: i32,
        ) -> i32;
        fn WinHttpGetProxyForUrl(
            handle: Handle,
            url: *const u16,
            options: *mut Options,
            info: *mut Info,
        ) -> i32;
        fn WinHttpCloseHandle(handle: Handle) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalFree(ptr: *mut u16) -> *mut u16;
    }

    unsafe fn take(ptr: *mut u16) -> String {
        if ptr.is_null() {
            return String::new();
        }
        // WinHTTP returns independently allocated, null-terminated UTF-16 strings.
        unsafe {
            let mut len = 0;
            while *ptr.add(len) != 0 {
                len += 1;
            }
            let value = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
            GlobalFree(ptr);
            value
        }
    }

    pub(super) fn settings() -> Settings {
        let mut config = Config::default();
        unsafe {
            if WinHttpGetIEProxyConfigForCurrentUser(&mut config) == 0 {
                return Settings::default();
            }
            let script = take(config.script);
            let list = take(config.proxy);
            let detect = config.auto_detect != 0;
            let auto = detect || !script.is_empty();
            if auto {
                let _ = AUTO.set(Auto {
                    detect,
                    script: script.encode_utf16().chain([0]).collect(),
                });
            }
            Settings {
                http: windows_server(&list, "http"),
                https: windows_server(&list, "https"),
                exceptions: take(config.bypass),
                auto,
            }
        }
    }

    pub(super) fn resolve(target: &str) -> Option<String> {
        let auto = AUTO.get()?;
        let origin = url::Url::parse(target).ok()?;
        let target: Vec<_> = target.encode_utf16().chain([0]).collect();
        let mut options = Options::default();
        if auto.detect {
            options.flags = 1;
            options.detect_flags = 3;
        }
        if auto.script.len() > 1 {
            options.flags |= 2;
            options.script = auto.script.as_ptr();
        }
        let mut info = Info::default();
        unsafe {
            let session = WinHttpOpen(null(), 1, null(), null(), 0);
            if session.is_null() {
                return None;
            }
            let ok = WinHttpSetTimeouts(session, 5000, 5000, 5000, 5000) != 0
                && WinHttpGetProxyForUrl(session, target.as_ptr(), &mut options, &mut info) != 0;
            WinHttpCloseHandle(session);
            if !ok {
                return None;
            }
            let list = take(info.proxy);
            let bypass = take(info.bypass);
            Some(windows_pac_answer(&origin, info.access, &list, &bypass))
        }
    }
}

#[cfg(any(target_os = "macos", test))]
fn mac_server(host: &str, port: u16, protocol: &str) -> Option<String> {
    let address = match host.parse::<std::net::Ipv6Addr>() {
        Ok(ip) => format!("[{ip}]:{port}"),
        Err(_) => format!("{host}:{port}"),
    };
    endpoint(&address, protocol, false)
}

#[cfg(any(target_os = "macos", test))]
fn mac_settings(text: &str) -> Settings {
    let field = |key: &str| {
        text.lines()
            .filter_map(|line| line.trim().split_once(" : "))
            .find_map(|(name, value)| (name == key).then_some(value.trim()))
    };
    let server = |key: &str, protocol: &str| {
        if field(&format!("{key}Enable")) != Some("1") {
            return None;
        }
        let host = field(&format!("{key}Proxy"))?;
        let port = field(&format!("{key}Port"))?.parse().ok()?;
        mac_server(host, port, protocol)
    };
    let socks = server("SOCKS", "socks5");
    let mut exceptions = text
        .lines()
        .skip_while(|line| !line.trim().starts_with("ExceptionsList :"))
        .skip(1)
        .take_while(|line| line.trim() != "}")
        .filter_map(|line| line.split_once(" : ").map(|(_, value)| value.trim()))
        .collect::<Vec<_>>();
    if field("ExcludeSimpleHostnames") == Some("1") {
        exceptions.push("<local>");
    }
    Settings {
        http: server("HTTP", "http").or_else(|| socks.clone()),
        https: server("HTTPS", "http").or(socks),
        exceptions: exceptions.join(","),
        auto: field("ProxyAutoConfigEnable") == Some("1")
            || field("ProxyAutoDiscoveryEnable") == Some("1"),
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use std::{
        ffi::{CStr, c_void},
        ptr::null,
    };
    type Ref = *const c_void;
    type Callback = unsafe extern "C" fn(*mut c_void, Ref, Ref);
    #[repr(C)]
    struct Context {
        version: isize,
        info: *mut c_void,
        retain: Ref,
        release: Ref,
        description: Ref,
    }
    #[link(name = "CFNetwork", kind = "framework")]
    unsafe extern "C" {
        static kCFProxyTypeKey: Ref;
        static kCFProxyTypeNone: Ref;
        static kCFProxyTypeHTTP: Ref;
        static kCFProxyTypeHTTPS: Ref;
        static kCFProxyTypeSOCKS: Ref;
        static kCFProxyTypeAutoConfigurationURL: Ref;
        static kCFProxyTypeAutoConfigurationJavaScript: Ref;
        static kCFProxyHostNameKey: Ref;
        static kCFProxyPortNumberKey: Ref;
        static kCFProxyAutoConfigurationURLKey: Ref;
        static kCFProxyAutoConfigurationJavaScriptKey: Ref;
        fn CFNetworkCopySystemProxySettings() -> Ref;
        fn CFNetworkCopyProxiesForURL(url: Ref, settings: Ref) -> Ref;
        fn CFNetworkExecuteProxyAutoConfigurationURL(
            script: Ref,
            target: Ref,
            callback: Callback,
            context: *mut Context,
        ) -> Ref;
        fn CFNetworkExecuteProxyAutoConfigurationScript(
            script: Ref,
            target: Ref,
            callback: Callback,
            context: *mut Context,
        ) -> Ref;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(value: Ref);
        fn CFEqual(a: Ref, b: Ref) -> u8;
        fn CFURLCreateWithBytes(
            allocator: Ref,
            bytes: *const u8,
            len: isize,
            encoding: u32,
            base: Ref,
        ) -> Ref;
        fn CFStringCreateWithCString(allocator: Ref, s: *const i8, encoding: u32) -> Ref;
        fn CFStringGetCString(value: Ref, s: *mut i8, size: isize, encoding: u32) -> u8;
        fn CFNumberGetValue(value: Ref, kind: isize, out: *mut i32) -> u8;
        fn CFArrayGetCount(array: Ref) -> isize;
        fn CFArrayGetValueAtIndex(array: Ref, index: isize) -> Ref;
        fn CFDictionaryGetValue(dict: Ref, key: Ref) -> Ref;
        fn CFRunLoopGetCurrent() -> Ref;
        fn CFRunLoopAddSource(rl: Ref, source: Ref, mode: Ref);
        fn CFRunLoopRemoveSource(rl: Ref, source: Ref, mode: Ref);
        fn CFRunLoopSourceInvalidate(source: Ref);
        fn CFRunLoopRunInMode(mode: Ref, seconds: f64, stop: u8) -> i32;
    }
    const UTF8: u32 = 0x08000100;
    struct Owned(Ref);
    impl Owned {
        unsafe fn new(value: Ref) -> Option<Self> {
            (!value.is_null()).then_some(value).map(Self)
        }
    }
    impl Drop for Owned {
        fn drop(&mut self) {
            unsafe { CFRelease(self.0) }
        }
    }

    pub(super) fn settings() -> Settings {
        std::process::Command::new("/usr/sbin/scutil")
            .arg("--proxy")
            .output()
            .ok()
            .filter(|output| output.status.success())
            .map(|output| mac_settings(&String::from_utf8_lossy(&output.stdout)))
            .unwrap_or_default()
    }

    pub(super) fn resolve(target: &str) -> Option<String> {
        unsafe {
            let url = Owned::new(CFURLCreateWithBytes(
                null(),
                target.as_ptr(),
                target.len() as isize,
                UTF8,
                null(),
            ))?;
            let settings = Owned::new(CFNetworkCopySystemProxySettings())?;
            let proxies = Owned::new(CFNetworkCopyProxiesForURL(url.0, settings.0))?;
            select(proxies.0, url.0)
        }
    }

    unsafe fn select(list: Ref, target: Ref) -> Option<String> {
        unsafe {
            (0..CFArrayGetCount(list)).find_map(|index| {
                let entry = CFArrayGetValueAtIndex(list, index);
                let get = |key| CFDictionaryGetValue(entry, key);
                let kind = get(kCFProxyTypeKey);
                if kind.is_null() {
                    return None;
                }
                let is = |expected| CFEqual(kind, expected) != 0;
                if is(kCFProxyTypeNone) {
                    return Some(String::new());
                }
                if !target.is_null() {
                    if is(kCFProxyTypeAutoConfigurationURL) {
                        return run(get(kCFProxyAutoConfigurationURLKey), target, false);
                    }
                    if is(kCFProxyTypeAutoConfigurationJavaScript) {
                        return run(get(kCFProxyAutoConfigurationJavaScriptKey), target, true);
                    }
                }
                let protocol = if is(kCFProxyTypeSOCKS) {
                    "socks5"
                } else if is(kCFProxyTypeHTTP) || is(kCFProxyTypeHTTPS) {
                    "http"
                } else {
                    return None;
                };
                let host = get(kCFProxyHostNameKey);
                let number = get(kCFProxyPortNumberKey);
                let mut buf = [0i8; 1024];
                let mut port = 0;
                if host.is_null()
                    || number.is_null()
                    || CFStringGetCString(host, buf.as_mut_ptr(), buf.len() as isize, UTF8) == 0
                    || CFNumberGetValue(number, 3, &mut port) == 0
                {
                    return None;
                }
                mac_server(
                    CStr::from_ptr(buf.as_ptr()).to_str().ok()?,
                    u16::try_from(port).ok()?,
                    protocol,
                )
            })
        }
    }

    unsafe extern "C" fn completed(info: *mut c_void, list: Ref, error: Ref) {
        if !list.is_null() && error.is_null() {
            unsafe {
                *info.cast::<Option<String>>() = select(list, null());
            }
        }
    }

    unsafe fn run(script: Ref, target: Ref, inline: bool) -> Option<String> {
        if script.is_null() {
            return None;
        }
        let mut result: Option<String> = None;
        let mut context = Context {
            version: 0,
            info: (&raw mut result).cast(),
            retain: null(),
            release: null(),
            description: null(),
        };
        unsafe {
            let mode = Owned::new(CFStringCreateWithCString(
                null(),
                c"gcode.proxy".as_ptr(),
                UTF8,
            ))?;
            let execute = if inline {
                CFNetworkExecuteProxyAutoConfigurationScript
            } else {
                CFNetworkExecuteProxyAutoConfigurationURL
            };
            let source = Owned::new(execute(script, target, completed, &mut context))?;
            let rl = CFRunLoopGetCurrent();
            // The callback only runs on this private mode. Invalidate before its stack context expires.
            CFRunLoopAddSource(rl, source.0, mode.0);
            CFRunLoopRunInMode(mode.0, 5.0, 1);
            CFRunLoopSourceInvalidate(source.0);
            CFRunLoopRemoveSource(rl, source.0, mode.0);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mac_static_and_exceptions() {
        let text = "ExceptionsList : <array> {\n  0 : *.local\n  1 : example.org\n}\nHTTPSEnable : 1\nHTTPSProxy : ::1\nHTTPSPort : 7890\nSOCKSEnable : 1\nSOCKSProxy : localhost\nSOCKSPort : 1080\nExcludeSimpleHostnames : 1\nProxyAutoConfigEnable : 1";
        let settings = mac_settings(text);
        assert_eq!(settings.https.as_deref(), Some("http://[::1]:7890"));
        assert_eq!(settings.http.as_deref(), Some("socks5://localhost:1080"));
        assert_eq!(settings.exceptions, "*.local,example.org,<local>");
        assert!(settings.auto);
        assert!(
            mac_settings(&text.replace("Enable : 1", "Enable : 0"))
                .https
                .is_none()
        );
    }

    #[test]
    fn windows_protocol_and_fallback() {
        let list = "socks=localhost:1080;http=a:81; HTTPS=b:82";
        assert_eq!(windows_server(list, "http").as_deref(), Some("http://a:81"));
        assert_eq!(
            windows_server(list, "https").as_deref(),
            Some("http://b:82")
        );
        assert_eq!(
            windows_server("localhost:7890", "https").as_deref(),
            Some("http://localhost:7890")
        );
        assert_eq!(
            windows_server("http=a:80;socks=b:81", "https").as_deref(),
            Some("socks5://b:81")
        );
        assert!(windows_server("http=a:80", "https").is_none());
        assert!(endpoint("user@localhost:7890", "http", false).is_none());
        assert!(endpoint("localhost:99999", "http", false).is_none());
        assert!(endpoint("localhost:0", "http", false).is_none());
        assert!(endpoint("socks4://localhost:1080", "http", false).is_none());
    }

    #[test]
    fn windows_pac_result_uses_its_own_bypass_and_never_falls_through_on_direct() {
        let target = url::Url::parse("https://api.example.org/").unwrap();
        let list = "http=plain:81;https=secure:82";
        assert_eq!(
            windows_pac_answer(&target, 3, list, "other;*.example.org"),
            ""
        );
        assert_eq!(
            windows_pac_answer(&target, 3, list, "example.org"),
            "http://secure:82"
        );
        assert_eq!(windows_pac_answer(&target, 3, "http=plain:81", ""), "");
        assert_eq!(windows_pac_answer(&target, 1, list, ""), "");
    }

    #[test]
    fn system_then_env_with_lan_bypass() {
        let settings = Settings {
            http: Some("http://localhost:7890".into()),
            exceptions: "<local>;*.example.org;localhost".into(),
            ..Settings::default()
        };
        let read = |key: &str| {
            Some(
                match key {
                    "http_proxy" => "ignored.example:81",
                    "HTTPS_PROXY" => " ",
                    "https_proxy" => "localhost:7891",
                    "ALL_PROXY" => "socks5h://localhost:1080",
                    "NO_PROXY" => "example.com,localhost",
                    "no_proxy" => "example.net",
                    _ => return None,
                }
                .to_owned(),
            )
        };
        let (http, https, bypass) = snapshot(&settings, read);
        assert_eq!(http.as_deref(), Some("http://localhost:7890"));
        assert_eq!(https.as_deref(), Some("http://localhost:7891"));
        for host in [
            "localhost",
            "127.0.0.0/8",
            "::1",
            "10.0.0.0/8",
            "192.168.0.0/16",
            "172.16.0.0/12",
            "fe80::/10",
            "fc00::/7",
            "example.com",
            "example.net",
        ] {
            assert_eq!(bypass.split(',').filter(|value| *value == host).count(), 1);
        }
        assert!(!bypass.contains("*.example.org"));
        assert!(!bypass.contains("<local>"));
        assert!(gcode_network::system_bypassed(
            "printer",
            &settings.exceptions
        ));
        assert!(gcode_network::system_bypassed(
            "sub.example.org",
            &settings.exceptions
        ));
        let (http, https, _) = snapshot(&Settings::default(), |key| {
            (key == "ALL_PROXY").then(|| read(key)).flatten()
        });
        assert_eq!(http.as_deref(), Some("socks5h://localhost:1080"));
        assert_eq!(http, https);
    }

    #[test]
    fn snapshot_does_not_change_environment() {
        let vars = || ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "NO_PROXY"].map(env::var_os);
        let before = vars();
        init_engine_network();
        assert!(before == vars());
    }
}
