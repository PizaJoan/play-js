//! One HTTP request from start to finish, on the thread that asks for it.

use std::sync::LazyLock;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use ureq::config::RedirectAuthHeaders;
use ureq::tls::{RootCerts, TlsConfig};
use ureq::{Agent, Error, ResponseExt, http};
use url::Url;

const TIME_LIMIT: Duration = Duration::from_secs(60);
const MAX_BODY: u64 = 50 << 20;
const MAX_REDIRECTS: u32 = 20;

#[derive(Debug, Deserialize)]
pub struct Request {
    pub url: String,
    pub method: String,
    pub headers: Vec<(String, String)>,
    pub redirect: Redirect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Redirect {
    Follow,
    /// Hand the redirect itself to the script.
    Manual,
    Error,
}

pub struct Response {
    pub head: Head,
    pub body: Vec<u8>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Head {
    pub url: String,
    pub redirected: bool,
    pub status: u16,
    pub status_text: String,
    pub headers: Vec<(String, String)>,
}

/// Shared by all runs, so that running again after an edit reuses the connection.
static AGENT: LazyLock<Agent> = LazyLock::new(|| {
    // The certificates of the system include the ones a company adds for its proxy.
    let tls = TlsConfig::builder().root_certs(RootCerts::PlatformVerifier);
    Agent::config_builder()
        .tls_config(tls.build())
        .http_status_as_error(false)
        .allow_non_standard_methods(true)
        .redirect_auth_headers(RedirectAuthHeaders::SameHost)
        .timeout_global(Some(TIME_LIMIT))
        .build()
        .into()
});

/// Fails with the reason when there is no complete response.
pub fn fetch(request: Request, body: Option<Vec<u8>>) -> Result<Response, String> {
    let mut url = Url::parse(&request.url)
        .map_err(|error| format!("\"{}\" is not a valid URL, {error}", request.url))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(format!("{}: is not supported", url.scheme()));
    }
    url.set_fragment(None);

    let mut head = http::Request::builder()
        .method(request.method.as_str())
        .uri(url.as_str());
    for (name, value) in &request.headers {
        head = head.header(name, value);
    }
    let sent = match body {
        Some(body) => head
            .body(body)
            .map_err(Error::from)
            .and_then(|sent| send(sent, request.redirect)),
        None => head
            .body(())
            .map_err(Error::from)
            .and_then(|sent| send(sent, request.redirect)),
    };
    sent.and_then(|response| receive(response, &url))
        .map_err(|error| match error {
            Error::RedirectFailed => "the server answered with a redirect".into(),
            Error::Timeout(_) => format!("no complete response in {} s", TIME_LIMIT.as_secs()),
            error => error.to_string(),
        })
}

fn send(
    request: http::Request<impl ureq::AsSendBody>,
    redirect: Redirect,
) -> Result<http::Response<ureq::Body>, Error> {
    let follow = redirect == Redirect::Follow;
    let request = AGENT
        .configure_request(request)
        .max_redirects(if follow { MAX_REDIRECTS } else { 0 })
        .build();
    let response = AGENT.run(request)?;
    let is_redirect = matches!(response.status().as_u16(), 301 | 302 | 303 | 307 | 308);
    if redirect == Redirect::Error && is_redirect {
        return Err(Error::RedirectFailed);
    }
    Ok(response)
}

fn receive(response: http::Response<ureq::Body>, asked: &Url) -> Result<Response, Error> {
    let url = response.get_uri().to_string();
    let status = response.status();
    let header = |(name, value): (&http::HeaderName, &http::HeaderValue)| {
        let value = String::from_utf8_lossy(value.as_bytes()).into_owned();
        (name.to_string(), value)
    };
    let head = Head {
        redirected: url != asked.as_str(),
        url,
        status: status.as_u16(),
        status_text: status.canonical_reason().unwrap_or_default().to_owned(),
        headers: response.headers().iter().map(header).collect(),
    };
    let body = response.into_body().into_with_config().limit(MAX_BODY);
    Ok(Response {
        head,
        body: body.read_to_vec()?,
    })
}
