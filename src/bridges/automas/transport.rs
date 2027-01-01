//! fastapi-mcp v0.4.0 server.py:238,312-354 and transport/http.py:21,52-56:
//! Streamable HTTP, stateful JSON mode. mcp-python v1.29.1 streamable_http_manager.py
//! assigns uuid4().hex. This transport session is NOT a Windows desktop session.
use super::VERSION;
use anyhow::{Context, Result, ensure};
use reqwest::{
    StatusCode,
    blocking::Client,
    header::{HeaderMap, HeaderValue},
    redirect, retry,
};
use serde_json::Value;
use std::{io::Read, time::Duration};

const SESSION: &str = "mcp-session-id";
const LIMIT: u64 = 8 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Endpoint {
    Mcp,
    Scripts,
    Queues,
}

impl Endpoint {
    fn url(self, port: u16) -> String {
        let path = match self {
            Self::Mcp => "/mcp",
            Self::Scripts => "/api/scripts/get",
            Self::Queues => "/api/queue/get",
        };
        format!("http://127.0.0.1:{port}{path}")
    }
}

fn session_header(headers: &HeaderMap, expected: Option<&HeaderValue>) -> Result<HeaderValue> {
    let values = headers.get_all(SESSION);
    let mut ids = values.iter();
    let id = ids.next().context("missing AUTO-MAS session")?;
    ensure!(
        ids.next().is_none()
            && id.as_bytes().len() == 32
            && id.as_bytes().iter().all(u8::is_ascii_hexdigit)
            && expected.is_none_or(|s| s == id),
        "invalid AUTO-MAS session"
    );
    let mut session = id.clone();
    session.set_sensitive(true);
    Ok(session)
}

pub(super) struct Local {
    client: Client,
    port: u16,
    session: Option<HeaderValue>,
    confirmed: bool,
}

impl Local {
    pub(super) fn new(port: u16) -> Result<Self> {
        ensure!(port != 0, "invalid AUTO-MAS port");
        let client = Client::builder()
            .no_proxy()
            .redirect(redirect::Policy::none())
            .retry(retry::never())
            .timeout(Duration::from_secs(10))
            .build()
            .ok()
            .context("AUTO-MAS client unavailable")?;
        Ok(Self {
            client,
            port,
            session: None,
            confirmed: false,
        })
    }

    pub(super) fn post(&mut self, endpoint: Endpoint, body: &Value) -> Result<Value> {
        let mcp = endpoint == Endpoint::Mcp;
        let notify = mcp && body.get("id").is_none();
        if notify {
            // read_with only notifies after checking the initialize reply and identity.
            self.confirmed = true;
        }
        let mut request = self.client.post(endpoint.url(self.port)).json(body);
        if mcp {
            request = request.header("accept", "application/json, text/event-stream");
            if let Some(session) = &self.session {
                request = request
                    .header(SESSION, session.clone())
                    .header("mcp-protocol-version", VERSION);
            }
        }
        let response = request
            .send()
            .ok()
            .context("AUTO-MAS loopback unavailable")?;
        let expected = if notify {
            StatusCode::ACCEPTED
        } else {
            StatusCode::OK
        };
        ensure!(
            response.status() == expected,
            "unexpected AUTO-MAS HTTP status"
        );
        if mcp {
            self.session = Some(session_header(response.headers(), self.session.as_ref())?);
        }
        if notify {
            return Ok(Value::Null);
        }
        let mut bytes = Vec::new();
        response
            .take(LIMIT + 1)
            .read_to_end(&mut bytes)
            .ok()
            .context("lost AUTO-MAS reply")?;
        ensure!(bytes.len() as u64 <= LIMIT, "oversized AUTO-MAS reply");
        serde_json::from_slice(&bytes)
            .ok()
            .context("invalid AUTO-MAS JSON")
    }
}

impl Drop for Local {
    fn drop(&mut self) {
        // Close only our MCP transport session, never an AUTO-MAS task.
        if self.confirmed
            && let Some(session) = self.session.take()
        {
            let _ = self
                .client
                .delete(Endpoint::Mcp.url(self.port))
                .header(SESSION, session)
                .header("mcp-protocol-version", VERSION)
                .timeout(Duration::from_secs(2))
                .send();
        }
    }
}

#[cfg(test)]
#[test]
fn session_must_be_unique_stable_and_sensitive() -> Result<()> {
    let mut headers = HeaderMap::new();
    assert!(session_header(&headers, None).is_err());
    let first = HeaderValue::from_static("aaaaaaaabbbb4ccc8dddeeeeeeeeeeee");
    headers.insert(SESSION, first.clone());
    let id = session_header(&headers, None)?;
    assert!(id.is_sensitive());
    assert!(session_header(&headers, Some(&id)).is_ok());
    headers.append(SESSION, first);
    assert!(session_header(&headers, Some(&id)).is_err());
    headers.insert(
        SESSION,
        HeaderValue::from_static("aaaaaaaabbbb4ccc8dddffffffffffff"),
    );
    assert!(session_header(&headers, Some(&id)).is_err());
    Ok(())
}
