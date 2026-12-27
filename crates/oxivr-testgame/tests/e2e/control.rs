//! Client of XRMimic's HTTP control API.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use serde_json::{Value, json};

pub struct Control {
    pub address: SocketAddr,
}

impl Control {
    /// The newest session, or null when none exists.
    pub fn session(&self) -> Result<Value, String> {
        Ok(self.json("GET", "/v1/state", None)?["session"].take())
    }

    /// Runs a script to its end. XRMimic holds the frames meanwhile, so `frames(n)` returns after
    /// the game has ended exactly n more frames.
    pub fn script(&self, source: &str) -> Result<(), String> {
        let report = self.json("POST", "/v1/script", Some(json!({ "source": source })))?;
        if report["passed"] == true {
            Ok(())
        } else {
            Err(format!("the script failed: {report}\n{source}"))
        }
    }

    /// The furthest state the session may reach: `SYNCHRONIZED` hides it, `IDLE` stops it,
    /// `FOCUSED` gives it back, `RESTART` stops it and starts it again at once. `LOSS_PENDING` is the
    /// end of this session, and the next one has no limit.
    pub fn limit(&self, state: &str) -> Result<(), String> {
        self.json("POST", "/v1/session", Some(json!({ "limit": state })))
            .map(drop)
    }

    /// Whether the player wears the headset. The game hears of it when it reads events, and the next
    /// session takes it over.
    pub fn presence(&self, present: bool) -> Result<(), String> {
        self.json("POST", "/v1/presence", Some(json!({ "present": present })))
            .map(drop)
    }

    /// Changes the headset; `settings` has the lines of a device file. The eye distance and the FOV
    /// change at once, the refresh rate and the picture size with the next session. With `headset=0`
    /// it is unplugged, but a running session goes on.
    pub fn device(&self, settings: &str) -> Result<(), String> {
        self.json("POST", "/v1/device", Some(json!({ "settings": settings })))
            .map(drop)
    }

    /// Asks the game to quit, like a player who closes the headset's window.
    pub fn close(&self) -> Result<(), String> {
        self.json("POST", "/v1/close", Some(json!({}))).map(drop)
    }

    /// The next frame's eyes side by side, as a BMP file.
    pub fn eyes(&self) -> Result<Vec<u8>, String> {
        self.request("GET", "/v1/capture/eyes?format=bmp&timeout_ms=10000", None)
    }

    fn json(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
        let reply = self.request(method, path, body)?;
        serde_json::from_slice(&reply).map_err(|e| format!("{method} {path}: bad JSON: {e}"))
    }

    /// One connection per request. With HTTP/1.0 the server never sends a chunked reply and closes
    /// the connection after it.
    fn request(&self, method: &str, path: &str, body: Option<Value>) -> Result<Vec<u8>, String> {
        let body = body.map(|b| b.to_string()).unwrap_or_default();
        let exchange = || {
            let mut stream = TcpStream::connect(self.address)?;
            stream.set_read_timeout(Some(Duration::from_secs(60)))?;
            let request = format!(
                "{method} {path} HTTP/1.0\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(request.as_bytes())?;
            let mut reply = Vec::new();
            stream.read_to_end(&mut reply)?;
            Ok::<_, std::io::Error>(reply)
        };
        let mut reply = exchange().map_err(|e| format!("{method} {path}: {e}"))?;
        let head = reply
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .ok_or_else(|| format!("{method} {path}: the reply has no header"))?;
        let content = reply.split_off(head + 4);
        let header = String::from_utf8_lossy(&reply);
        if header.split_whitespace().nth(1) != Some("200") {
            return Err(format!(
                "{method} {path}: {} {}",
                header.lines().next().unwrap_or_default(),
                String::from_utf8_lossy(&content)
            ));
        }
        Ok(content)
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::thread::JoinHandle;

    use super::*;

    /// Answers one request and gives back its first line and its body.
    fn server(reply: &'static str) -> (Control, JoinHandle<(String, String)>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let thread = std::thread::spawn(move || {
            let mut stream = BufReader::new(listener.accept().unwrap().0);
            let mut header = Vec::new();
            loop {
                let mut line = String::new();
                stream.read_line(&mut line).unwrap();
                if line == "\r\n" {
                    break;
                }
                header.push(line.trim_end().to_owned());
            }
            let length = header
                .iter()
                .find_map(|line| line.strip_prefix("Content-Length: "))
                .unwrap();
            let mut body = vec![0; length.parse().unwrap()];
            stream.read_exact(&mut body).unwrap();
            stream.get_mut().write_all(reply.as_bytes()).unwrap();
            (header.swap_remove(0), String::from_utf8(body).unwrap())
        });
        (Control { address }, thread)
    }

    #[test]
    fn state_gives_the_session() {
        let (control, server) =
            server("HTTP/1.0 200 OK\r\nX: y\r\n\r\n{\"session\": {\"frames_shown\": 12}}");
        assert_eq!(control.session().unwrap()["frames_shown"], 12);
        assert_eq!(server.join().unwrap().0, "GET /v1/state HTTP/1.0");
    }

    #[test]
    fn script_is_sent_as_json_and_must_pass() {
        let source = "put(\"left\", #{});";
        let (control, thread) = server("HTTP/1.1 200 OK\r\n\r\n{\"passed\": true}");
        control.script(source).unwrap();
        let (line, body) = thread.join().unwrap();
        assert_eq!(line, "POST /v1/script HTTP/1.0");
        assert_eq!(
            serde_json::from_str::<Value>(&body).unwrap(),
            json!({ "source": source })
        );

        let (control, thread) =
            server("HTTP/1.1 200 OK\r\n\r\n{\"passed\": false, \"error\": \"no session\"}");
        assert!(control.script(source).unwrap_err().contains("no session"));
        thread.join().unwrap();
    }

    #[test]
    fn changes_of_the_headset() {
        const OK: &str = "HTTP/1.0 200 OK\r\n\r\n{\"ok\": true}";
        let sent = |change: fn(&Control) -> Result<(), String>| {
            let (control, thread) = server(OK);
            change(&control).unwrap();
            let (line, body) = thread.join().unwrap();
            (line, serde_json::from_str::<Value>(&body).unwrap())
        };
        let (line, body) = sent(|control| control.presence(false));
        assert_eq!(line, "POST /v1/presence HTTP/1.0");
        assert_eq!(body, json!({ "present": false }));
        let (line, body) = sent(|control| control.device("eye_width=640\nheadset=0"));
        assert_eq!(line, "POST /v1/device HTTP/1.0");
        assert_eq!(body, json!({ "settings": "eye_width=640\nheadset=0" }));
    }

    #[test]
    fn another_status_is_an_error_with_the_text_of_the_reply() {
        let (control, thread) = server("HTTP/1.1 404 Not Found\r\n\r\n{\"error\": \"no limit\"}");
        let text = control.limit("IDLE").unwrap_err();
        assert!(text.contains("404") && text.contains("no limit"), "{text}");
        thread.join().unwrap();
    }

    #[test]
    fn a_reply_without_a_header_is_an_error() {
        let (control, thread) = server("");
        assert!(control.eyes().is_err());
        thread.join().unwrap();
    }
}
