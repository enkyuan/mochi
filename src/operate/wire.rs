//! A connection of its own to the browser. Every call through `headless_chrome` waits about a
//! tenth of a second for its socket, and to operate a control takes ten of them.
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    io::ErrorKind,
    net::TcpStream,
    time::{Duration, Instant},
};
use tungstenite::{Message, WebSocket, protocol::WebSocketConfig, stream::MaybeTlsStream};

/// The longest that one call may take.
const ANSWER: Duration = Duration::from_secs(45);
/// How long the socket is listened to at a time.
const LISTEN: Duration = Duration::from_millis(20);

pub(super) struct Wire {
    socket: WebSocket<MaybeTlsStream<TcpStream>>,
    calls: u64,
}

/// Who is told what happens in the browser, between the answers. It may send, but not wait.
pub(super) trait Told {
    fn event(&mut self, wire: &mut Wire, event: &Value) -> Result<()>;
}

impl Wire {
    /// `browser`: the address it takes connections at.
    pub fn to(browser: &str) -> Result<Wire> {
        let config = WebSocketConfig::default()
            .max_message_size(None)
            .max_frame_size(None);
        let (mut socket, _) = tungstenite::client::connect_with_config(browser, Some(config), 3)
            .context("connect to the browser")?;
        match socket.get_mut() {
            MaybeTlsStream::Plain(stream) => {
                stream.set_read_timeout(Some(LISTEN))?;
                stream.set_nodelay(true)?;
            }
            _ => bail!("the browser is not on this machine"),
        }
        Ok(Wire { socket, calls: 0 })
    }

    /// Ask something of the browser, or of what a session is attached to; says as which number.
    pub fn send(&mut self, session: Option<&str>, method: &str, params: Value) -> Result<u64> {
        self.calls += 1;
        let mut message = json!({"id": self.calls, "method": method, "params": params});
        if let Some(session) = session {
            message["sessionId"] = json!(session);
        }
        self.socket.send(Message::text(message.to_string()))?;
        Ok(self.calls)
    }

    /// The next answer, once every event before it is dealt with; `None` when nothing comes soon.
    pub fn next(&mut self, told: &mut impl Told) -> Result<Option<Value>> {
        let message = match self.socket.read() {
            Ok(Message::Text(text)) => text,
            Ok(_) => return Ok(None),
            Err(tungstenite::Error::Io(error))
                if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
            {
                return Ok(None);
            }
            Err(error) => return Err(error).context("the browser is gone"),
        };
        let message: Value = serde_json::from_str(&message)?;
        if message["id"].is_u64() {
            return Ok(Some(message));
        }
        told.event(self, &message)?;
        Ok(None)
    }

    pub fn call(
        &mut self,
        told: &mut impl Told,
        session: Option<&str>,
        method: &str,
        params: Value,
    ) -> Result<Value> {
        let id = self.send(session, method, params)?;
        let end = Instant::now() + ANSWER;
        loop {
            if let Some(mut message) = self.next(told)?
                && message["id"] == id
            {
                let error = &message["error"]["message"];
                ensure!(error.is_null(), "{method}: {error}");
                return Ok(message["result"].take());
            }
            ensure!(Instant::now() < end, "{method}: no answer in {ANSWER:?}");
        }
    }
}
