//! One request budget for every CatsEye check, manifest, file and retry in this process.
use anyhow::{Result, bail, ensure};
use std::{
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

const SPACING: Duration = Duration::from_millis(100);

#[derive(Default)]
struct Gate {
    next: Option<Instant>,
    paused_until: Option<Instant>,
}

impl Gate {
    // Reserve only the next start. Queued workers must see any new server pause.
    fn reserve(&mut self, now: Instant) -> Result<Duration> {
        if let Some(end) = self.paused_until.filter(|end| *end > now) {
            bail!("CatsEyeXI downloads paused. Retry in {} seconds.", (end - now).as_secs().max(1));
        }
        if let Some(next) = self.next.filter(|next| *next > now) {
            return Ok(next - now);
        }
        self.next = Some(now + SPACING);
        Ok(Duration::ZERO)
    }
}

pub(crate) struct Client {
    agent: ureq::Agent,
    gate: Mutex<Gate>,
}

fn retry_delay(value: &str) -> Option<Duration> {
    if let Ok(seconds) = value.parse::<u64>() {
        return Some(Duration::from_secs(seconds));
    }
    let date = jiff::fmt::rfc2822::parse(value).ok()?.timestamp();
    let seconds = date.as_second() - jiff::Timestamp::now().as_second();
    Some(Duration::from_secs(seconds.max(0) as u64))
}

impl Client {
    pub(crate) fn new() -> Self {
        Self::configured(true)
    }

    #[cfg(test)]
    fn for_test() -> Self {
        Self::configured(false)
    }

    fn configured(https_only: bool) -> Self {
        let config = ureq::Agent::config_builder()
            .https_only(https_only)
            .max_redirects(0)
            .http_status_as_error(false)
            .user_agent(concat!("vana-client/", env!("CARGO_PKG_VERSION")))
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_body(Some(Duration::from_secs(90)))
            .timeout_recv_response(Some(Duration::from_secs(45)));
        #[cfg(test)]
        let config = config.proxy(None);
        Self { agent: config.build().into(), gate: Mutex::default() }
    }

    fn wait(&self, cancel: &AtomicBool) -> Result<()> {
        loop {
            ensure!(!cancel.load(Ordering::Relaxed), "Stopped. Check again to resume before playing.");
            let delay = self.gate.lock().unwrap().reserve(Instant::now())?;
            if delay.is_zero() {
                return Ok(());
            }
            std::thread::sleep(delay.min(SPACING));
        }
    }

    #[cfg(test)]
    fn get(&self, url: &str, cancel: &AtomicBool) -> Result<ureq::Body> {
        self.fetch(url, cancel, Ok)
    }

    /// A successful status can still be followed by a broken stream. Each attempt
    /// gets its own body and starts its temporary output over, under the same gate.
    pub(crate) fn fetch<T>(
        &self,
        url: &str,
        cancel: &AtomicBool,
        mut consume: impl FnMut(ureq::Body) -> Result<T>,
    ) -> Result<T> {
        for attempt in 0..3 {
            self.wait(cancel)?;
            let mut request = self.agent.get(url);
            if url.ends_with("/launcher.json") {
                request = request.header("Cache-Control", "no-cache");
            }
            match request.call() {
                Ok(response) if response.status().as_u16() == 200 => match consume(response.into_body()) {
                    Err(e) if attempt < 2 && interrupted(&e) => {}
                    result => return result,
                },
                Ok(response) => {
                    let status = response.status().as_u16();
                    let retry = response.headers().get("Retry-After");
                    if status == 429 || (status == 503 && retry.is_some()) {
                        let delay = retry
                            .and_then(|h| h.to_str().ok())
                            .and_then(retry_delay)
                            .unwrap_or(Duration::from_secs(60))
                            .max(Duration::from_secs(1));
                        let mut gate = self.gate.lock().unwrap();
                        let now = Instant::now();
                        let end = now.checked_add(delay).unwrap_or(now + Duration::from_secs(86400));
                        gate.paused_until = gate.paused_until.max(Some(end));
                        bail!("CatsEyeXI downloads paused by server (HTTP {status}). Resume later.");
                    }
                    ensure!((500..600).contains(&status) && attempt < 2, "CatsEyeXI returned HTTP {status}");
                }
                Err(e)
                    if attempt < 2
                        && matches!(
                            e,
                            ureq::Error::Io(_)
                                | ureq::Error::Timeout(_)
                                | ureq::Error::ConnectionFailed
                                | ureq::Error::HostNotFound
                        ) => {}
                Err(e) => return Err(e.into()),
            }
            let mut gate = self.gate.lock().unwrap();
            gate.next = gate.next.max(Some(Instant::now() + Duration::from_secs(1 << attempt)));
        }
        unreachable!()
    }
}

fn interrupted(error: &anyhow::Error) -> bool {
    use std::io::{Error, ErrorKind::*};
    let io = match error.downcast_ref::<ureq::Error>() {
        Some(ureq::Error::Io(e)) => Some(e),
        Some(ureq::Error::Timeout(_)) => return true,
        _ => error.downcast_ref::<Error>(),
    };
    io.is_some_and(|e| {
        matches!(
            e.kind(),
            UnexpectedEof | ConnectionReset | ConnectionAborted | TimedOut | BrokenPipe | NotConnected | WouldBlock
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
    };

    fn serve(replies: &[&'static str]) -> Result<(String, std::thread::JoinHandle<Vec<String>>)> {
        let socket = TcpListener::bind("127.0.0.1:0")?;
        let url = format!("http://{}", socket.local_addr()?);
        let replies = replies.to_vec();
        let server = std::thread::spawn(move || {
            let mut headers = Vec::new();
            for reply in replies {
                let (mut stream, _) = socket.accept().unwrap();
                headers.extend(
                    BufReader::new(&stream).lines().map_while(std::result::Result::ok).take_while(|s| !s.is_empty()),
                );
                let (status, body) = if reply == "cut" { ("200 OK", "o") } else { (reply, "ok") };
                write!(stream, "HTTP/1.1 {status}\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{body}").unwrap();
            }
            headers
        });
        Ok((url, server))
    }

    #[test]
    fn interrupted_body_restarts_only_that_file() -> Result<()> {
        let (url, server) = serve(&["cut", "200 OK"])?;
        let client = Client::for_test();
        let data = client.fetch(&url, &AtomicBool::new(false), |mut body| Ok(body.read_to_vec()?))?;
        assert_eq!(data, b"ok");
        assert_eq!(server.join().unwrap().iter().filter(|s| s.starts_with("GET ")).count(), 2);
        Ok(())
    }

    #[test]
    fn server_pause_prevents_another_download_and_preserves_vana_identity() -> Result<()> {
        let (url, server) = serve(&["429 Too Many Requests\r\nRetry-After: 120"])?;
        let client = Client::for_test();
        let cancel = AtomicBool::new(false);
        assert!(client.get(&format!("{url}/launcher.json"), &cancel).unwrap_err().to_string().contains("paused"));
        assert!(server.join().unwrap().iter().any(|s| s.to_ascii_lowercase().starts_with("user-agent: vana-client/")));
        // The server is gone. A second attempt must hit the same local pause.
        assert!(client.get(&format!("{url}/asset"), &cancel).unwrap_err().to_string().contains("paused"));
        Ok(())
    }

    #[test]
    fn gate_spaces_starts_even_after_idle_and_cancels_promptly() -> Result<()> {
        let mut gate = Gate::default();
        let now = Instant::now();
        for at in [now, now + Duration::from_secs(8)] {
            assert_eq!(gate.reserve(at)?, Duration::ZERO);
            assert_eq!(gate.reserve(at)?, Duration::from_millis(100));
            assert_eq!(gate.reserve(at + Duration::from_millis(99))?, Duration::from_millis(1));
        }
        let cancel = AtomicBool::new(true);
        assert!(Client::new().get("https://example.invalid", &cancel).unwrap_err().to_string().contains("Stopped"));
        Ok(())
    }

    #[test]
    fn transient_retry_revalidates_the_same_config() -> Result<()> {
        let (url, server) = serve(&["502 Bad Gateway", "200 OK"])?;
        let start = Instant::now();
        let mut body = Client::for_test().get(&format!("{url}/launcher.json"), &AtomicBool::new(false))?;
        assert_eq!(body.read_to_string()?, "ok");
        assert!(start.elapsed() >= Duration::from_secs(1));
        let headers = server.join().unwrap();
        assert_eq!(headers.iter().filter(|s| s.eq_ignore_ascii_case("cache-control: no-cache")).count(), 2);
        Ok(())
    }

    #[test]
    fn redirects_and_permanent_refusals_do_not_retry() -> Result<()> {
        for response in ["302 Found\r\nLocation: /other", "403 Forbidden", "404 Not Found"] {
            let (url, server) = serve(&[response])?;
            let error = Client::for_test().get(&url, &AtomicBool::new(false)).unwrap_err();
            assert!(error.to_string().contains(&response[..3]), "{error}");
            server.join().unwrap();
        }
        Ok(())
    }

    #[test]
    fn unavailable_server_can_pause_all_workers_until_an_http_date() -> Result<()> {
        assert_eq!(retry_delay("120"), Some(Duration::from_secs(120)));
        assert_eq!(retry_delay("invalid"), None);
        let (url, server) = serve(&["503 Unavailable\r\nRetry-After: Fri, 01 Jan 2100 00:00:00 GMT"])?;
        let client = Client::for_test();
        let error = client.get(&url, &AtomicBool::new(false)).unwrap_err();
        assert!(error.to_string().contains("paused"));
        server.join().unwrap();
        assert!(client.gate.lock().unwrap().paused_until.unwrap() > Instant::now() + Duration::from_secs(86400));
        Ok(())
    }
}
