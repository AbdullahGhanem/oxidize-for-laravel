//! CSRF protection for Rust routes that pages rendered by the PHP app call.
//!
//! [`PhpCsrf`] checks the token the way PHP's `PreventRequestForgery::tokensMatch()` does, but
//! against the PHP session's `_token`. The Rust app's own `PreventRequestForgery` checks the
//! Rust session instead, so routes using `PhpCsrf` skip it:
//!
//! ```ignore
//! route
//!     .middleware(PhpCsrf)
//!     .without_middleware::<PreventRequestForgery>()
//!     .group(|route| {
//!         route.post("/cart/items", cart::store);
//!     });
//! ```
//!
//! Unlike PHP's middleware, `PhpCsrf` doesn't accept a request on `Sec-Fetch-Site:
//! same-origin` alone: it always needs the token.

use laravel::errors::Status;
use laravel::http::{Method, Middleware, Next, Request, Response};
use subtle::ConstantTimeEq;

use crate::cookie::PREFIX_LENGTH;
use crate::session::{PhpSession, PhpSessions};

/// Rejects `POST`, `PUT`, `PATCH` and `DELETE` requests whose CSRF token doesn't match the PHP
/// session's, with a `419` like PHP.
#[derive(Debug, Clone, Copy, Default)]
pub struct PhpCsrf;

impl Middleware for PhpCsrf {
    async fn handle(&self, mut request: Request, next: Next) -> laravel::Result<Response> {
        // PreventRequestForgery::isReading()...
        if matches!(
            *request.method(),
            Method::GET | Method::HEAD | Method::OPTIONS
        ) {
            return Ok(next.run(request).await);
        }

        let session = PhpSession::of(&request).await?;
        let given = token_from_request(&mut request).await?;

        let matches = match (session.csrf_token(), given) {
            (Some(expected), Some(given)) => {
                bool::from(expected.as_bytes().ct_eq(given.as_bytes()))
            }
            _ => false,
        };
        if !matches {
            return Err(laravel::Error::from(CsrfTokenMismatch));
        }

        Ok(next.run(request).await)
    }
}

#[laravel::input]
struct CsrfInput {
    #[serde(rename = "_token")]
    token: Option<String>,
}

/// `PreventRequestForgery::getTokenFromRequest()`: the `_token` input, else the `X-CSRF-TOKEN`
/// header, else the `X-XSRF-TOKEN` header, which holds the encrypted `XSRF-TOKEN` cookie. Its
/// prefix is cut off without being checked (`CookieValuePrefix::remove()`), and a value that
/// won't decrypt counts as no token.
async fn token_from_request(request: &mut Request) -> laravel::Result<Option<String>> {
    request.load_input().await?;

    // `$request->input('_token') ?: $request->header('X-CSRF-TOKEN')`: empty counts as missing...
    let input = request
        .parse::<CsrfInput>()
        .ok()
        .and_then(|input| input.token);
    if let Some(token) = input.filter(|token| !token.is_empty()) {
        return Ok(Some(token));
    }
    if let Some(token) = request
        .header("x-csrf-token")
        .filter(|token| !token.is_empty())
    {
        return Ok(Some(token.to_owned()));
    }

    let Some(header) = request.header("x-xsrf-token").map(str::to_owned) else {
        return Ok(None);
    };
    let sessions = laravel::resolve::<PhpSessions>().await?;

    Ok(sessions
        .encrypter()
        .decrypt_string(&header)
        .ok()
        .and_then(|plaintext| plaintext.get(PREFIX_LENGTH..).map(<[u8]>::to_vec))
        .and_then(|token| String::from_utf8(token).ok()))
}

/// The CSRF token is missing or wrong (PHP's `TokenMismatchException`).
#[derive(Debug, thiserror::Error, Status)]
#[error("CSRF token mismatch.")]
#[status(419)]
pub struct CsrfTokenMismatch;
