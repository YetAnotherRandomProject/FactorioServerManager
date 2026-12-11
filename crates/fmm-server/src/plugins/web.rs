//! Routes HTTP et WebSocket montées par les plugins sous `/api/ext/<id>/…`.
//!
//! Le manager authentifie (route publique ou rôle minimum), puis relaie : une requête HTTP devient la
//! requête JSON-RPC `http` ; une WebSocket est acceptée ou refusée par la requête `ws.open`, puis ses
//! messages arrivent en notifications `ws.message` et le plugin écrit avec `ws.send`.

use axum::body::Body;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::{FromRequestParts, Request, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use serde_json::{Map, Value, json};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

use super::host::{Conn, RpcError, failed, invalid};
use crate::api::ApiError;
use crate::auth;
use crate::state::{Account, App, Role};

/// Corps de requête relayé au plugin, au plus.
const MAX_BODY: usize = 8 << 20;
/// Message WebSocket, au plus.
const MAX_WS_MESSAGE: usize = 8 << 20;
const HTTP_TIMEOUT: Duration = Duration::from_secs(30);
const OPEN_TIMEOUT: Duration = Duration::from_secs(10);

pub type WsOut = Message;

#[derive(Clone, Debug)]
pub struct Route {
    /// `/` ou `/a/b` (sans `/` final).
    pub path: String,
    /// `None` : publique (sans connexion).
    pub role: Option<Role>,
}

impl Route {
    fn covers(&self, path: &str) -> bool {
        self.path == "/" || path == self.path || path.strip_prefix(&self.path).is_some_and(|r| r.starts_with('/'))
    }
}

/// Chemin de route : commence par `/`, segments non vides, sans `.`/`..` ni caractère douteux.
fn normalize(path: &str) -> Option<String> {
    let path = path.trim();
    if !path.starts_with('/') || path.len() > 200 {
        return None;
    }
    let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    if segs.iter().any(|s| *s == "." || *s == ".." || !s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.~".contains(c))) {
        return None;
    }
    Some(format!("/{}", segs.join("/")))
}

fn role_param(p: &Value) -> Result<Option<Role>, RpcError> {
    match p["auth"].as_str().unwrap_or("admin") {
        "public" => Ok(None),
        "moderator" => Ok(Some(Role::Moderator)),
        "admin" => Ok(Some(Role::Admin)),
        "owner" => Ok(Some(Role::Owner)),
        other => Err(invalid(format!("« auth » inconnu : {other} (public, moderator, admin, owner)"))),
    }
}

/// `http.register` : `path` (préfixe, `/` par défaut), `auth` (`admin` par défaut).
pub(super) fn register(conn: &Conn, p: &Value) -> Result<Value, RpcError> {
    let path = normalize(p["path"].as_str().unwrap_or("/")).ok_or_else(|| invalid("chemin invalide (ex. « / », « /hook », « /api/v1 »)"))?;
    let role = role_param(p)?;
    let mut routes = conn.routes.lock().unwrap();
    routes.retain(|r| r.path != path);
    routes.push(Route { path: path.clone(), role });
    Ok(json!({ "url": format!("/api/ext/{}{}", conn.id, if path == "/" { "/" } else { &path }) }))
}

pub(super) fn unregister(conn: &Conn, p: &Value) -> Result<Value, RpcError> {
    let path = normalize(p["path"].as_str().unwrap_or("/")).ok_or_else(|| invalid("chemin invalide"))?;
    conn.routes.lock().unwrap().retain(|r| r.path != path);
    Ok(json!({}))
}

fn socket_param(p: &Value) -> Result<u64, RpcError> {
    p["conn"].as_u64().ok_or_else(|| invalid("paramètre « conn » manquant"))
}

/// `ws.send` : `conn`, et `text` ou `binary` (base64).
pub(super) fn send(conn: &Conn, p: &Value) -> Result<Value, RpcError> {
    let sock = socket_param(p)?;
    let msg = if let Some(t) = p["text"].as_str() {
        Message::Text(t.into())
    } else if let Some(b) = p["binary"].as_str() {
        Message::Binary(B64.decode(b).map_err(|_| invalid("« binary » : base64 invalide"))?.into())
    } else {
        return Err(invalid("« text » ou « binary » attendu"));
    };
    let sockets = conn.sockets.lock().unwrap();
    let tx = sockets.get(&sock).ok_or_else(|| failed(format!("WebSocket {sock} fermée")))?;
    tx.send(msg).map_err(|_| failed(format!("WebSocket {sock} fermée")))?;
    Ok(json!({}))
}

/// `ws.close` : `conn`, `code` (1000), `reason`.
pub(super) fn close(conn: &Conn, p: &Value) -> Result<Value, RpcError> {
    let sock = socket_param(p)?;
    let code = p["code"].as_u64().unwrap_or(1000).clamp(1000, 4999) as u16;
    let reason: String = p["reason"].as_str().unwrap_or("").chars().take(100).collect();
    if let Some(tx) = conn.sockets.lock().unwrap().remove(&sock) {
        let _ = tx.send(Message::Close(Some(CloseFrame { code, reason: reason.into() })));
    }
    Ok(json!({}))
}

fn headers_json(h: &HeaderMap) -> Value {
    let mut m = Map::new();
    for (k, v) in h {
        // Le cookie de session reste au manager.
        if k == header::COOKIE {
            continue;
        }
        if let Ok(v) = v.to_str() {
            m.entry(k.as_str().to_string())
                .and_modify(|e| {
                    if let Value::String(s) = e {
                        s.push_str(", ");
                        s.push_str(v);
                    }
                })
                .or_insert_with(|| Value::String(v.to_string()));
        }
    }
    Value::Object(m)
}

fn user_json(u: &Option<Account>) -> Value {
    match u {
        Some(a) => json!({ "username": a.username, "role": auth::role_label(a.role) }),
        None => Value::Null,
    }
}

fn plain(status: StatusCode, msg: &str) -> Response {
    ApiError(status, msg.to_string()).into_response()
}

/// `ANY /api/ext/{id}` et `/api/ext/{id}/{*rest}`.
pub async fn handle(State(app): State<App>, req: Request) -> Response {
    let full = req.uri().path().to_string();
    let rest = full.strip_prefix("/ext/").unwrap_or("");
    let (id, sub) = match rest.split_once('/') {
        Some((i, s)) => (i.to_string(), format!("/{s}")),
        None => (rest.to_string(), "/".to_string()),
    };
    let Some(conn) = app.plugins.conn(&id) else {
        return plain(StatusCode::NOT_FOUND, &format!("plugin « {id} » introuvable ou arrêté"));
    };
    let route = {
        let routes = conn.routes.lock().unwrap();
        routes.iter().filter(|r| r.covers(&sub)).max_by_key(|r| r.path.len()).cloned()
    };
    let Some(route) = route else {
        return plain(StatusCode::NOT_FOUND, "route introuvable");
    };
    let user = auth::current(&app, req.headers());
    if let Some(min) = route.role {
        match &user {
            None => return plain(StatusCode::UNAUTHORIZED, "connexion requise"),
            Some(a) if a.role < min => return plain(StatusCode::FORBIDDEN, "action réservée à un rôle supérieur"),
            _ => {}
        }
    }
    let query = req.uri().query().unwrap_or("").to_string();
    let is_ws = req.headers().get(header::UPGRADE).and_then(|v| v.to_str().ok()).is_some_and(|v| v.eq_ignore_ascii_case("websocket"));
    let (mut parts, body) = req.into_parts();
    if is_ws {
        let ws = match WebSocketUpgrade::from_request_parts(&mut parts, &app).await {
            Ok(ws) => ws,
            Err(e) => return e.into_response(),
        };
        return open(&app, conn, ws, &sub, &query, &parts.headers, &user).await;
    }
    let bytes = match axum::body::to_bytes(body, MAX_BODY).await {
        Ok(b) => b,
        Err(_) => return plain(StatusCode::PAYLOAD_TOO_LARGE, "corps de requête trop gros"),
    };
    let mut params = json!({
        "method": parts.method.as_str(),
        "path": sub,
        "query": query,
        "headers": headers_json(&parts.headers),
        "user": user_json(&user),
    });
    if !bytes.is_empty() {
        match std::str::from_utf8(&bytes) {
            Ok(s) => params["body"] = json!(s),
            Err(_) => params["body_base64"] = json!(B64.encode(&bytes)),
        }
    }
    match conn.request("http", params, HTTP_TIMEOUT).await {
        Ok(v) => response(&v),
        Err(e) => {
            app.plugins.log(&conn.id, "warn", format!("HTTP {} {sub} : {e:#}", parts.method));
            plain(StatusCode::BAD_GATEWAY, &format!("{e:#}"))
        }
    }
}

/// Réponse du plugin : `status`, `headers`, et `body` (texte), `body_base64` ou `json`.
fn response(v: &Value) -> Response {
    let status = v["status"].as_u64().and_then(|s| StatusCode::from_u16(s as u16).ok()).unwrap_or(StatusCode::OK);
    let (body, default_type) = if let Some(j) = v.get("json") {
        (Body::from(j.to_string()), "application/json")
    } else if let Some(b) = v["body_base64"].as_str() {
        match B64.decode(b) {
            Ok(b) => (Body::from(b), "application/octet-stream"),
            Err(_) => return plain(StatusCode::BAD_GATEWAY, "réponse du plugin : body_base64 invalide"),
        }
    } else {
        (Body::from(v["body"].as_str().unwrap_or("").to_string()), "text/plain; charset=utf-8")
    };
    let mut resp = Response::new(body);
    *resp.status_mut() = status;
    let h = resp.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(default_type));
    if let Some(m) = v["headers"].as_object() {
        for (k, val) in m {
            let (Ok(name), Some(Ok(val))) = (HeaderName::try_from(k.as_str()), val.as_str().map(HeaderValue::from_str)) else { continue };
            // Le plugin ne pose pas de cookie sur le domaine du manager.
            if name == header::SET_COOKIE {
                continue;
            }
            h.insert(name, val);
        }
    }
    resp
}

async fn open(app: &App, conn: Arc<Conn>, ws: WebSocketUpgrade, path: &str, query: &str, headers: &HeaderMap, user: &Option<Account>) -> Response {
    let sock = app.plugins.next_socket();
    // Le canal existe avant la réponse du plugin : il peut écrire dès `ws.open`.
    let (tx, rx) = mpsc::unbounded_channel::<Message>();
    conn.sockets.lock().unwrap().insert(sock, tx);
    let params = json!({ "conn": sock, "path": path, "query": query, "headers": headers_json(headers), "user": user_json(user) });
    let refuse = |status: StatusCode, msg: &str| {
        conn.sockets.lock().unwrap().remove(&sock);
        plain(status, msg)
    };
    match conn.request("ws.open", params, OPEN_TIMEOUT).await {
        Ok(v) if v["accept"] == json!(true) => {}
        Ok(v) => {
            let status = v["status"].as_u64().and_then(|s| StatusCode::from_u16(s as u16).ok()).filter(|s| s.is_client_error()).unwrap_or(StatusCode::FORBIDDEN);
            return refuse(status, v["reason"].as_str().unwrap_or("connexion refusée par le plugin"));
        }
        Err(e) => return refuse(StatusCode::BAD_GATEWAY, &format!("{e:#}")),
    }
    ws.max_message_size(MAX_WS_MESSAGE).on_upgrade(move |socket| relay(conn, sock, socket, rx))
}

async fn relay(conn: Arc<Conn>, sock: u64, mut socket: WebSocket, mut rx: mpsc::UnboundedReceiver<Message>) {
    let mut closed_by_plugin = false;
    let mut close = json!({ "conn": sock });
    loop {
        tokio::select! {
            m = socket.recv() => match m {
                Some(Ok(Message::Text(t))) => conn.notify("ws.message", json!({ "conn": sock, "text": t.as_str() })),
                Some(Ok(Message::Binary(b))) => conn.notify("ws.message", json!({ "conn": sock, "binary": B64.encode(&b) })),
                Some(Ok(Message::Close(f))) => {
                    if let Some(f) = f {
                        close["code"] = json!(f.code);
                        close["reason"] = json!(f.reason.as_str());
                    }
                    break;
                }
                Some(Ok(_)) => {}
                Some(Err(_)) | None => break,
            },
            o = rx.recv() => match o {
                Some(msg) => {
                    let is_close = matches!(msg, Message::Close(_));
                    if socket.send(msg).await.is_err() || is_close {
                        closed_by_plugin = is_close;
                        break;
                    }
                }
                None => {
                    // Plugin arrêté.
                    let _ = socket.send(Message::Close(Some(CloseFrame { code: 1001, reason: "plugin arrêté".into() }))).await;
                    closed_by_plugin = true;
                    break;
                }
            },
        }
    }
    conn.sockets.lock().unwrap().remove(&sock);
    if !closed_by_plugin {
        conn.notify("ws.close", close);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_paths() {
        assert_eq!(normalize("/").as_deref(), Some("/"));
        assert_eq!(normalize("/hook/").as_deref(), Some("/hook"));
        assert_eq!(normalize("//a//b").as_deref(), Some("/a/b"));
        assert_eq!(normalize("hook"), None);
        assert_eq!(normalize("/a/../b"), None);
        assert_eq!(normalize("/a b"), None);
    }

    #[test]
    fn covers_prefixes() {
        let r = Route { path: "/hook".into(), role: None };
        assert!(r.covers("/hook"));
        assert!(r.covers("/hook/github"));
        assert!(!r.covers("/hooks"));
        assert!(Route { path: "/".into(), role: None }.covers("/anything"));
    }
}
