//! Optional AI inline completions, called from Rust (never from the WebView).
//! Zero network calls are made when `aiProvider` is `"off"`. API keys are never
//! logged, never returned to JS, and redacted from every error message.
use crate::store::{Settings, Store};
use serde_json::{json, Value as Json};
use std::io::Read;
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(4);
const MAX_LINES: usize = 6;
const MAX_PREFIX_CHARS: usize = 1600;
const MAX_SUFFIX_CHARS: usize = 400;
const MAX_RESPONSE_BYTES: u64 = 128 * 1024;

pub fn default_model(provider: &str) -> &'static str {
    match provider {
        "ollama" => "qwen2.5-coder:1.5b",
        "openai" => "gpt-4o-mini",
        "anthropic" => "claude-3-5-haiku-latest",
        "gemini" => "gemini-2.0-flash",
        _ => "",
    }
}

pub fn default_url(provider: &str) -> &'static str {
    match provider {
        "ollama" => "http://127.0.0.1:11434",
        "openai" => "https://api.openai.com/v1",
        "anthropic" => "https://api.anthropic.com",
        "gemini" => "https://generativelanguage.googleapis.com",
        _ => "",
    }
}

pub fn status(settings: &Settings, store: &Store) -> Json {
    json!({
        "provider": settings.ai_provider,
        "model": settings.ai_model,
        "url": settings.ai_url,
        "hasKey": store.ai_key_read().is_some(),
    })
}

pub fn redact(message: &str, key: Option<&str>) -> String {
    let mut out = message.to_string();
    if let Some(k) = key.map(str::trim).filter(|k| !k.is_empty()) {
        out = out.replace(k, "[redacted]");
    }
    out
}

fn trim_end_slash(url: &str) -> &str {
    url.trim_end_matches('/')
}

fn tail_chars(text: &str, max_chars: usize) -> &str {
    let total = text.chars().count();
    if total <= max_chars {
        return text;
    }
    let start = text.char_indices().nth(total - max_chars).map_or(0, |(i, _)| i);
    &text[start..]
}

fn head_chars(text: &str, max_chars: usize) -> &str {
    text.char_indices().nth(max_chars).map_or(text, |(i, _)| &text[..i])
}

fn build_prompt(path: &str, prefix: &str, suffix: &str) -> String {
    let before = tail_chars(prefix, MAX_PREFIX_CHARS);
    let after = head_chars(suffix, MAX_SUFFIX_CHARS);
    let ext = path.rsplit('.').next().unwrap_or("tanda");
    format!(
        "You are an inline code completion engine for {ext} (Tanda is a typed language close to Rust).\n\
Return ONLY the exact raw code continuation to insert at <CURSOR>.\n\
Do not repeat text before <CURSOR>, do not wrap in markdown fences, no explanations, at most {MAX_LINES} lines.\n\
<PREFIX>\n{before}<CURSOR>{after}\n</SUFFIX>"
    )
}

/// Strips accidental markdown fences, trims trailing blank lines, and caps line count.
pub fn clean_suggestion(raw: &str) -> Option<String> {
    let mut text = raw.replace("\r\n", "\n");
    let trimmed_start = text.trim_start();
    if trimmed_start.starts_with("```") {
        let after_fence = trimmed_start.find('\n').map_or("", |i| &trimmed_start[i + 1..]);
        let body = after_fence.rfind("\n```").or_else(|| after_fence.rfind("```")).map_or(after_fence, |i| &after_fence[..i]);
        text = body.to_string();
    }
    // Strip leading newline only if it looks like a full replacement line was not intended?
    // Keep indentation/leading spaces intact; cap trailing whitespace-only lines.
    while text.ends_with('\n') {
        text.pop();
    }
    if text.trim().is_empty() {
        return None;
    }
    let lines: Vec<&str> = text.split('\n').take(MAX_LINES).collect();
    let capped = lines.join("\n");
    if capped.trim().is_empty() {
        None
    } else {
        Some(capped)
    }
}

fn endpoint_and_body(settings: &Settings, prompt: &str) -> Result<(String, Json, &'static str, String), String> {
    let provider = settings.ai_provider.as_str();
    if provider == "off" {
        return Err("AI completions are disabled".into());
    }
    let base = trim_end_slash(if settings.ai_url.trim().is_empty() { default_url(provider) } else { settings.ai_url.trim() });
    let model = if settings.ai_model.trim().is_empty() { default_model(provider) } else { settings.ai_model.trim() };
    if model.is_empty() {
        return Err("no model configured".into());
    }
    match provider {
        "ollama" => Ok((
            format!("{base}/api/generate"),
            json!({
                "model": model,
                "prompt": prompt,
                "stream": false,
                "options": { "temperature": 0.1, "num_predict": 160 }
            }),
            "ollama",
            model.into(),
        )),
        "openai" => {
            let url = if base.ends_with("/chat/completions") { base.to_string() } else { format!("{base}/chat/completions") };
            Ok((
                url,
                json!({
                    "model": model,
                    "messages": [
                        { "role": "system", "content": "Output only raw code completion text without markdown fences or explanation." },
                        { "role": "user", "content": prompt }
                    ],
                    "temperature": 0.1,
                    "max_tokens": 160
                }),
                "openai",
                model.into(),
            ))
        }
        "anthropic" => {
            let url = if base.ends_with("/messages") {
                base.to_string()
            } else if base.ends_with("/v1") {
                format!("{base}/messages")
            } else {
                format!("{base}/v1/messages")
            };
            Ok((
                url,
                json!({
                    "model": model,
                    "max_tokens": 160,
                    "temperature": 0.1,
                    "system": "Output only raw code completion text without markdown fences or explanation.",
                    "messages": [{ "role": "user", "content": prompt }]
                }),
                "anthropic",
                model.into(),
            ))
        }
        "gemini" => {
            let url =
                if base.ends_with(":generateContent") { base.to_string() } else { format!("{base}/v1beta/models/{model}:generateContent") };
            Ok((
                url,
                json!({
                    "contents": [{ "parts": [{ "text": prompt }] }],
                    "generationConfig": { "temperature": 0.1, "maxOutputTokens": 160 }
                }),
                "gemini",
                model.into(),
            ))
        }
        other => Err(format!("unknown AI provider: {other}")),
    }
}

fn parse_response(provider: &str, body: &Json) -> Result<String, String> {
    let text = match provider {
        "ollama" => body["response"].as_str(),
        "openai" => body["choices"][0]["message"]["content"].as_str(),
        "anthropic" => body["content"]
            .as_array()
            .and_then(|arr| arr.iter().find_map(|item| (item["type"] == "text").then(|| item["text"].as_str()).flatten())),
        "gemini" => body["candidates"][0]["content"]["parts"][0]["text"].as_str(),
        _ => None,
    };
    text.map(str::to_string).ok_or_else(|| "unexpected response format from provider".into())
}

fn agent() -> ureq::Agent {
    let config = ureq::Agent::config_builder().timeout_global(Some(TIMEOUT)).http_status_as_error(false).build();
    config.into()
}

fn post_json(settings: &Settings, key: Option<&str>, prompt: &str) -> Result<String, String> {
    let (url, body, provider, _model) = endpoint_and_body(settings, prompt)?;
    if matches!(provider, "openai" | "anthropic" | "gemini") && key.is_none_or(|k| k.trim().is_empty()) {
        return Err(format!("API key required for {provider}"));
    }
    let http = agent();
    let mut req = http.post(&url).header("content-type", "application/json");
    if let Some(k) = key.map(str::trim).filter(|k| !k.is_empty()) {
        req = match provider {
            "openai" => req.header("authorization", &format!("Bearer {k}")),
            "anthropic" => req.header("x-api-key", k).header("anthropic-version", "2023-06-01"),
            "gemini" => req.header("x-goog-api-key", k),
            _ => req,
        };
    }
    let payload = body.to_string();
    let resp = req.send(payload.as_bytes()).map_err(|e| redact(&e.to_string(), key))?;
    let status_code = resp.status().as_u16();
    let mut bytes = Vec::new();
    let _ = resp.into_body().into_reader().take(MAX_RESPONSE_BYTES).read_to_end(&mut bytes);
    let text = String::from_utf8_lossy(&bytes);
    if !(200..300).contains(&status_code) {
        let brief: String = redact(text.trim(), key).chars().take(180).collect();
        return Err(if brief.is_empty() { format!("HTTP {status_code}") } else { format!("HTTP {status_code}: {brief}") });
    }
    let parsed: Json = serde_json::from_slice(&bytes).map_err(|e| redact(&format!("invalid JSON: {e}"), key))?;
    parse_response(provider, &parsed).map_err(|e| redact(&e, key))
}

pub fn complete(settings: &Settings, store: &Store, path: &str, prefix: &str, suffix: &str) -> Json {
    if settings.ai_provider == "off" || !settings.inline_suggestions {
        return json!({ "suggestion": null, "source": "off" });
    }
    let key = store.ai_key_read();
    let prompt = build_prompt(path, prefix, suffix);
    match post_json(settings, key.as_deref(), &prompt) {
        Ok(raw) => json!({ "suggestion": clean_suggestion(&raw), "source": "ai" }),
        Err(_) => json!({ "suggestion": null, "source": "off" }),
    }
}

pub fn test_connection(settings: &Settings, store: &Store) -> Json {
    if settings.ai_provider == "off" {
        return json!({ "ok": false, "message": "Select an AI provider first." });
    }
    let key = store.ai_key_read();
    let prompt = build_prompt("test.tanda", "let x = ", "");
    match post_json(settings, key.as_deref(), &prompt) {
        Ok(raw) => {
            let preview = clean_suggestion(&raw).unwrap_or_default();
            let short: String = preview.lines().next().unwrap_or("").chars().take(60).collect();
            json!({
                "ok": true,
                "message": if short.is_empty() { "Connected.".into() } else { format!("Connected: {short}") }
            })
        }
        Err(err) => json!({ "ok": false, "message": redact(&err, key.as_deref()) }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;
    use std::thread;

    fn mock_server(status: &str, body: &'static str) -> (String, thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let status = status.to_string();
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            let mut buf = [0u8; 8192];
            let mut req = String::new();
            loop {
                let n = stream.read(&mut buf).unwrap_or(0);
                if n == 0 {
                    break;
                }
                req.push_str(&String::from_utf8_lossy(&buf[..n]));
                if let Some(idx) = req.find("\r\n\r\n") {
                    let headers = &req[..idx];
                    let content_len: usize = headers
                        .lines()
                        .find_map(|l| {
                            let (k, v) = l.split_once(':')?;
                            k.eq_ignore_ascii_case("content-length").then(|| v.trim().parse().ok()).flatten()
                        })
                        .unwrap_or(0);
                    let got = req.len() - (idx + 4);
                    if got >= content_len {
                        break;
                    }
                }
            }
            let resp = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(resp.as_bytes());
            req
        });
        (format!("http://{addr}"), handle)
    }

    fn settings_for(provider: &str, url: String) -> Settings {
        Settings { ai_provider: provider.into(), ai_url: url, ai_model: "test-model".into(), ..Settings::default() }
    }

    #[test]
    fn clean_suggestion_strips_fences_and_caps_lines() {
        assert_eq!(clean_suggestion("```tanda\nlet x = 1;\nlet y = 2;\n```"), Some("let x = 1;\nlet y = 2;".into()));
        assert_eq!(clean_suggestion("   \n\n  "), None);
        let many = (1..=10).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n");
        assert_eq!(clean_suggestion(&many).unwrap().lines().count(), MAX_LINES);
    }

    #[test]
    fn off_provider_makes_no_call_and_key_is_never_returned() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().to_path_buf());
        let saved = store.ai_key_save("secret-xyz-123").unwrap();
        assert!(saved);
        let s = Settings::default();
        let st = status(&s, &store);
        assert_eq!(st["hasKey"], true);
        assert!(!st.to_string().contains("secret-xyz-123"));
        assert_eq!(complete(&s, &store, "a.tanda", "let ", ""), json!({ "suggestion": null, "source": "off" }));
        assert_eq!(store.ai_key_save("   ").unwrap(), false);
        assert_eq!(status(&s, &store)["hasKey"], false);
    }

    #[test]
    fn ollama_request_and_response() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().to_path_buf());
        let (url, handle) = mock_server("200 OK", r#"{"response":"1 + 2;"}"#);
        let out = complete(&settings_for("ollama", url), &store, "a.tanda", "let x = ", "");
        let req = handle.join().unwrap();
        assert!(req.starts_with("POST /api/generate "), "{req}");
        assert!(req.contains("test-model"), "{req}");
        assert_eq!(out, json!({ "suggestion": "1 + 2;", "source": "ai" }));
    }

    #[test]
    fn openai_request_auth_and_fence_strip() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().to_path_buf());
        store.ai_key_save("sk-openai-secret").unwrap();
        let (url, handle) = mock_server("200 OK", r#"{"choices":[{"message":{"content":"```rust\n42;\n```"}}]}"#);
        let out = complete(&settings_for("openai", url), &store, "a.tanda", "let x = ", "");
        let req = handle.join().unwrap();
        assert!(req.starts_with("POST /chat/completions "), "{req}");
        assert!(req.to_ascii_lowercase().contains("authorization: bearer sk-openai-secret"), "{req}");
        assert_eq!(out, json!({ "suggestion": "42;", "source": "ai" }));
    }

    #[test]
    fn anthropic_request_headers_and_response() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().to_path_buf());
        store.ai_key_save("sk-ant-secret").unwrap();
        let (url, handle) = mock_server("200 OK", r#"{"content":[{"type":"text","text":"true;"}]}"#);
        let out = complete(&settings_for("anthropic", url), &store, "a.tanda", "let ok = ", "");
        let req = handle.join().unwrap();
        assert!(req.starts_with("POST /v1/messages "), "{req}");
        assert!(req.to_ascii_lowercase().contains("x-api-key: sk-ant-secret"), "{req}");
        assert_eq!(out, json!({ "suggestion": "true;", "source": "ai" }));
    }

    #[test]
    fn gemini_request_headers_and_response() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().to_path_buf());
        store.ai_key_save("gem-secret-key").unwrap();
        let (url, handle) = mock_server("200 OK", r#"{"candidates":[{"content":{"parts":[{"text":"\"hi\";"}]}}]}"#);
        let out = complete(&settings_for("gemini", url), &store, "a.tanda", "let s = ", "");
        let req = handle.join().unwrap();
        assert!(req.starts_with("POST /v1beta/models/test-model:generateContent "), "{req}");
        assert!(req.to_ascii_lowercase().contains("x-goog-api-key: gem-secret-key"), "{req}");
        assert_eq!(out, json!({ "suggestion": "\"hi\";", "source": "ai" }));
    }

    #[test]
    fn errors_redact_api_key_and_handle_http_failure() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().to_path_buf());
        store.ai_key_save("super-secret-token").unwrap();
        let (url, handle) = mock_server("401 Unauthorized", r#"{"error":"bad key super-secret-token"}"#);
        let res = test_connection(&settings_for("openai", url), &store);
        let _ = handle.join().unwrap();
        assert_eq!(res["ok"], false);
        let msg = res["message"].as_str().unwrap();
        assert!(!msg.contains("super-secret-token"), "{msg}");
        assert!(msg.contains("[redacted]"), "{msg}");
    }
}
