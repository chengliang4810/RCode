use gcode_network::{configure_with_system_bypass, proxy_for, system_bypassed};
use reqwest::Url;

#[test]
fn windows_exception_rules_match_whole_hosts() {
    for (list, host, expected) in [
        ("", "example.com", false),
        ("<local>", "intranet", true),
        ("<local>", "example.com", false),
        ("<local>", "::1", false),
        ("*.corp.com", "a.b.corp.com", true),
        ("*.corp.com", "corp.com", false),
        ("*.CORP.com", "Wiki.Corp.Com.", true),
        (".corp.com", "wiki.corp.com", true),
        (".corp.com", "corp.com", false),
        ("corp.com", "corp.com", true),
        ("corp.com", "wiki.corp.com", false),
        ("corp.com", "notcorp.com", false),
        ("10.*;192.168.*", "192.168.0.7", true),
        ("10.*;192.168.*", "11.0.0.1", false),
        ("10.0.0.0/8", "10.9.9.9", true),
        ("10.0.0.0/8", "::ffff:10.9.9.9", true),
        ("10.0.0.0/8", "example.com", false),
        ("fe80::/10", "fe80::1", true),
        ("[2001:db8::1]:8080", "[2001:db8::1]", true),
        ("foo.com:8080", "foo.com", true),
        ("*.a.com <local>\t*.b.com", "x.b.com", true),
        ("<-loopback>;*.a.com", "b.com", false),
        ("http://*.a.com", "x.a.com", true),
        ("*", "anything.example", true),
        ("api-**-v*.*.example", "api-us-v1.east.example", true),
        ("api-*-v*.*.example", "api-us-v1.example", false),
        ("abc*bc", "abc", false),
    ] {
        assert_eq!(system_bypassed(host, list), expected, "{list} / {host}");
    }
}

#[test]
fn system_and_environment_rules_remain_distinct_in_the_snapshot() {
    let proxy = "http://proxy.example:8080";
    configure_with_system_bypass(
        None,
        Some(proxy.into()),
        "env.example:8080".into(),
        "system.example:8080;*.internal.example;api-*.example",
    );
    let select = |target| proxy_for(&Url::parse(target).unwrap());
    for url in [
        "https://system.example",
        "https://api-us.example",
        "https://a.b.internal.example",
        "https://sub.env.example:8080",
    ] {
        assert_eq!(select(url), None, "{url}");
    }
    for url in [
        "https://sub.system.example",
        "https://internal.example",
        "https://env.example",
    ] {
        assert_eq!(select(url).as_deref(), Some(proxy), "{url}");
    }
}
