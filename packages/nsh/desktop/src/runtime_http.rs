use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use ureq::{Agent, Proxy};

pub(crate) static HTTP: Pool = Pool::new(Some(Duration::from_secs(60)));
pub(crate) static SSE: Pool = Pool::new(None);

pub(crate) struct Pool {
    timeout: Option<Duration>,
    direct: OnceLock<Agent>,
    proxied: Mutex<Option<(String, Agent)>>,
}

impl Pool {
    const fn new(timeout: Option<Duration>) -> Self {
        Self {
            timeout,
            direct: OnceLock::new(),
            proxied: Mutex::new(None),
        }
    }

    fn build(&self, proxy: Option<Proxy>) -> Agent {
        Agent::config_builder()
            .proxy(proxy)
            .http_status_as_error(false)
            .max_redirects(0)
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_global(self.timeout)
            .build()
            .into()
    }

    pub(crate) fn agent(&self, target: &str) -> Result<Agent, String> {
        let url = url::Url::parse(target).map_err(|_| "invalid_url".to_owned())?;
        let Some(endpoint) = gcode_network::proxy_for(&url) else {
            return Ok(self.direct.get_or_init(|| self.build(None)).clone());
        };
        // PAC may change the selected proxy. Retain only the last pool per transport.
        let mut cached = self.proxied.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((previous, agent)) = cached.as_ref()
            && previous == &endpoint
        {
            return Ok(agent.clone());
        }
        let proxy = Proxy::new(&endpoint).map_err(|_| "invalid_proxy".to_owned())?;
        let agent = self.build(Some(proxy));
        *cached = Some((endpoint, agent.clone()));
        Ok(agent)
    }
}
