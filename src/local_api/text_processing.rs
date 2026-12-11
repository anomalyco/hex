//! `POST /processing?process=global`: Global mode's output processing for a
//! text the client already has, for example a transcript from another speech
//! engine (Labs › Process API transcripts). The answer's `processed` is what
//! `POST /transcriptions?process=global` would return for the same raw
//! transcript and language.
//!
//! The query, the lab gates, and the one processing slot are the same as on
//! `/transcriptions` and are decided before the body is read.

use std::net::TcpStream;

use serde::Deserialize;

use super::http::{HttpRequest, HttpResponse, body_read_response, read_body_bounded};
use super::{HttpContext, RequestAction, UPLOAD_DEADLINE, processing};

pub(super) const PATH: &str = "/processing";

/// The largest JSON body `/processing` accepts.
const MAX_TEXT_BYTES: usize = 256 * 1024;

/// What `/processing` admitted before its body arrives.
pub(super) struct Admitted {
    pub content_length: usize,
    pub body_prefix: Vec<u8>,
    pub guard: processing::Guard,
    pub language: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Body {
    text: String,
}

/// Admits one request: `process` must name a mode (only `global` today),
/// the lab and the processing slot must allow it, and the body must be a
/// bounded JSON document.
pub(super) fn action(request: HttpRequest, processing: &processing::Processing) -> RequestAction {
    let respond = |status, code| RequestAction::Respond(HttpResponse::code(status, code));
    let wanted = match processing::wanted(&request.path) {
        Ok(wanted) => wanted,
        Err(code) => return respond(400, code),
    };
    // Unlike `/transcriptions`, processing is the whole point of this call.
    if !wanted {
        return respond(400, "invalid-request");
    }
    let Some(language) = language(&request.path) else {
        return respond(400, "invalid-request");
    };
    let guard = match processing::gate(true, processing) {
        Ok(Some(guard)) => guard,
        Ok(None) => return respond(400, "invalid-request"),
        Err(response) => return RequestAction::Respond(response),
    };
    if !request.has_content_type("application/json") {
        return respond(415, "unsupported-content-type");
    }
    let Some(content_length) = request.content_length else {
        return respond(411, "length-required");
    };
    if content_length > MAX_TEXT_BYTES {
        return respond(413, "request-too-large");
    }
    RequestAction::ProcessText(Admitted {
        content_length,
        body_prefix: request.body_prefix,
        guard,
        language,
    })
}

/// The `language` query parameter, defaulting to `en` as `/transcriptions`
/// does. It only steers language-specific steps, so any short language tag
/// (or `auto`) is accepted; a repeated or malformed one is refused.
fn language(path: &str) -> Option<String> {
    let query = path
        .split_once('?')
        .map(|(_, query)| query)
        .unwrap_or_default();
    let mut language = None;
    for (name, value) in url::form_urlencoded::parse(query.as_bytes()) {
        if name != "language" {
            continue;
        }
        let valid = !value.is_empty()
            && value.len() <= 16
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-');
        if language.is_some() || !valid {
            return None;
        }
        language = Some(value.into_owned());
    }
    Some(language.unwrap_or_else(|| "en".into()))
}

/// Reads the text and answers with it and its processed form. Returns
/// `None` when Hex is quitting and the client should get no answer.
pub(super) fn respond(
    stream: &mut TcpStream,
    admitted: Admitted,
    context: &HttpContext,
) -> Option<HttpResponse> {
    let Admitted {
        content_length,
        mut body_prefix,
        guard,
        language,
    } = admitted;
    if let Err(error) = read_body_bounded(
        stream,
        content_length,
        &mut body_prefix,
        &context.shutdown,
        MAX_TEXT_BYTES,
        UPLOAD_DEADLINE,
    ) {
        return match error {
            super::http::BodyReadError::Shutdown => None,
            error => Some(body_read_response(error)),
        };
    }
    let Ok(body) = serde_json::from_slice::<Body>(&body_prefix) else {
        return Some(HttpResponse::code(400, "invalid-request"));
    };
    let processed = guard.text(&body.text, &language, &context.shutdown);
    Some(HttpResponse::json(
        200,
        &serde_json::json!({ "text": body.text, "processed": processed }),
    ))
}

#[cfg(test)]
mod tests {
    use super::super::processing::tests::{off, on, on_without_processor, send, start};
    use super::*;

    fn post(api: &super::super::LocalApi, path: &str, body: &str) -> (u16, String) {
        send(
            api,
            &format!(
                "POST {path} HTTP/1.1\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
                api.document.token,
                body.len()
            ),
            body.as_bytes(),
        )
    }

    #[test]
    fn a_text_gets_the_same_processing_as_a_transcript() {
        let api = start(on());
        let (status, body) = post(&api, "/processing?process=global", r#"{"text":"hi there"}"#);
        assert_eq!(status, 200, "{body}");
        let body: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(
            body,
            serde_json::json!({ "text": "hi there", "processed": "hi there [en] processed" })
        );

        let (status, body) = post(
            &api,
            "/processing?process=1&language=de",
            r#"{"text":"hallo"}"#,
        );
        assert_eq!(status, 200, "{body}");
        let body: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(body["processed"], "hallo [de] processed");
    }

    #[test]
    fn the_gates_match_transcriptions() {
        let text = r#"{"text":"hi"}"#;
        assert_eq!(
            post(&start(off()), "/processing?process=global", text),
            (403, r#"{"code":"processing-disabled"}"#.into())
        );
        assert_eq!(
            post(
                &start(on_without_processor()),
                "/processing?process=global",
                text
            ),
            (409, r#"{"code":"processing-unavailable"}"#.into())
        );
        let processing = on();
        let api = start(processing.clone());
        let _busy = processing::gate(true, &processing).ok().flatten().unwrap();
        assert_eq!(
            post(&api, "/processing?process=global", text),
            (429, r#"{"code":"queue-full"}"#.into())
        );
    }

    #[test]
    fn a_malformed_request_is_invalid() {
        let api = start(on());
        for (path, body) in [
            ("/processing", r#"{"text":"hi"}"#),
            ("/processing?process=local", r#"{"text":"hi"}"#),
            ("/processing?process=global&language=", r#"{"text":"hi"}"#),
            (
                "/processing?process=global&language=en&language=de",
                r#"{"text":"hi"}"#,
            ),
            ("/processing?process=global", r#"{"text":1}"#),
            ("/processing?process=global", r#"{"text":"hi","mode":"x"}"#),
            ("/processing?process=global", "hi"),
        ] {
            assert_eq!(
                post(&api, path, body),
                (400, r#"{"code":"invalid-request"}"#.into()),
                "{path} {body}"
            );
        }
    }
}
