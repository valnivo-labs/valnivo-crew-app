//! Card 1071: the app's connector against a fake hub over a real WebSocket (the hub's side of src/vnb/mux.ts):
//! the token travels in Sec-WebSocket-Protocol, HELLO lists the localhost ports, a localhost.vnb open reaches this computer's app and
//! echoes through with flow control, refusals are the hub's codes, heartbeats are answered, a revoked BYE stops for good.
use futures_util::{SinkExt, StreamExt};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::Message;
use vnb_connector::{tunnel_for_test, Opts, Status};

fn f(t: u8, sid: u32, p: &[u8]) -> Message {
    let mut b = vec![t];
    b.extend_from_slice(&sid.to_be_bytes());
    b.extend_from_slice(p);
    Message::Binary(b)
}
fn j(t: u8, sid: u32, v: serde_json::Value) -> Message {
    f(t, sid, v.to_string().as_bytes())
}

/// a local app on this computer: echoes what it gets
async fn echo() -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let (mut s, _) = l.accept().await.unwrap();
            tokio::spawn(async move {
                let mut b = vec![0u8; 65536];
                loop {
                    match s.read(&mut b).await {
                        Ok(0) | Err(_) => { let _ = s.shutdown().await; return; }
                        Ok(n) => { if s.write_all(&b[..n]).await.is_err() { return; } }
                    }
                }
            });
        }
    });
    port
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_connector_speaks_vnb_v1() {
    let app_port = echo().await;
    let hub = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://127.0.0.1:{}/vnb/tunnel", hub.local_addr().unwrap().port());
    let hubt = tokio::spawn(async move {
        let (s, _) = hub.accept().await.unwrap();
        let mut proto = String::new();
        let mut ws = tokio_tungstenite::accept_hdr_async(s, |req: &Request, mut resp: Response| {
            proto = req.headers().get("sec-websocket-protocol").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
            resp.headers_mut().insert("sec-websocket-protocol", HeaderValue::from_static("vnb.v1"));
            Ok(resp)
        })
        .await
        .unwrap();
        assert_eq!(proto, "vnb.v1, tok123", "the token goes in Sec-WebSocket-Protocol, never the URL");
        async fn ws_next(ws: &mut tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>) -> Option<Vec<u8>> {
            loop {
                match ws.next().await {
                    Some(Ok(Message::Binary(b))) => return Some(b),
                    Some(Ok(_)) => continue,
                    _ => return None,
                }
            }
        }
        // HELLO
        let h = ws_next(&mut ws).await.unwrap();
        assert_eq!(h[0], 8);
        let hello: serde_json::Value = serde_json::from_slice(&h[5..]).unwrap();
        assert_eq!(hello["localhost"], serde_json::json!([app_port]), "the ports the person allowed, nothing else");
        assert_eq!(hello["max_streams"], 32);
        // heartbeat
        ws.send(j(9, 0, serde_json::json!({ "t": 42 }))).await.unwrap();
        let r = ws_next(&mut ws).await.unwrap();
        assert_eq!(r[0], 10);
        assert_eq!(serde_json::from_slice::<serde_json::Value>(&r[5..]).unwrap()["t"], 42);
        // refusals: loopback without local, another port, a localhost port not allowed, a name other than localhost for a local open
        for (sid, open, code) in [
            (1u32, serde_json::json!({ "host": "127.0.0.1", "port": 80, "priv": [] }), "address_denied"),
            (2, serde_json::json!({ "host": "example.com", "port": 22 }), "port_denied"),
            (3, serde_json::json!({ "host": "localhost", "port": 3999, "local": true }), "port_denied"),
            (4, serde_json::json!({ "host": "evil.test", "port": app_port, "local": true }), "protocol"),
            (5, serde_json::json!({ "host": "10.35.200.24", "port": 443, "priv": ["10.0.0.0/8"] }), "lan_not_allowed"),
            (6, serde_json::json!({ "host": "BAD HOST", "port": 80 }), "protocol"),
        ] {
            ws.send(j(1, sid, open)).await.unwrap();
            let r = ws_next(&mut ws).await.unwrap();
            assert_eq!((r[0], u32::from_be_bytes([r[1], r[2], r[3], r[4]])), (3, sid), "OPEN_ERR for {sid}");
            assert_eq!(serde_json::from_slice::<serde_json::Value>(&r[5..]).unwrap()["code"], code, "{sid}");
        }
        // a localhost.vnb open on the allowed port: OPEN_OK, then 300 KB echoed (more than one window: credit must flow)
        ws.send(j(1, 7, serde_json::json!({ "host": "localhost", "port": app_port, "local": true, "to": 5000 }))).await.unwrap();
        let r = ws_next(&mut ws).await.unwrap();
        assert_eq!(r[0], 2, "OPEN_OK");
        assert_eq!(serde_json::from_slice::<serde_json::Value>(&r[5..]).unwrap()["ip"], "127.0.0.1");
        let total = 300 * 1024;
        let data: Vec<u8> = (0..total).map(|i| (i % 251) as u8).collect();
        let mut got: Vec<u8> = Vec::new();
        let mut sent = 0usize;
        let mut acked_back = 0usize;
        while got.len() < total {
            if sent < total {
                let n = (total - sent).min(32 * 1024);
                ws.send(f(4, 7, &data[sent..sent + n])).await.unwrap();
                sent += n;
            }
            while let Ok(Some(b)) = tokio::time::timeout(Duration::from_millis(if sent < total { 5 } else { 3000 }), ws_next(&mut ws)).await {
                match b[0] {
                    4 => {
                        got.extend_from_slice(&b[5..]);
                        acked_back += b.len() - 5;
                        if acked_back >= 64 * 1024 { ws.send(f(7, 7, &(acked_back as u32).to_be_bytes())).await.unwrap(); acked_back = 0; }
                    }
                    7 => {}
                    t => panic!("unexpected frame {t}"),
                }
                if got.len() >= total { break; }
            }
        }
        assert_eq!(got, data, "the bytes came back whole and in order");
        // the hub ends its side: the app's side ends, then the stream is closed
        ws.send(f(5, 7, &[])).await.unwrap();
        let mut seen = vec![];
        while let Ok(Some(b)) = tokio::time::timeout(Duration::from_secs(3), ws_next(&mut ws)).await { seen.push(b[0]); if b[0] == 6 { break; } }
        assert!(seen.contains(&5) && seen.contains(&6), "END then RESET closed: {seen:?}");
        // revoked: the connector stops for good
        ws.send(j(11, 0, serde_json::json!({ "reason": "revoked" }))).await.unwrap();
        let _ = tokio::time::timeout(Duration::from_secs(3), ws.next()).await;
    });
    let opts = Opts { lan: false, localhost: vec![app_port, 22] };    // 22 is never allowed: cleaned away
    let (r, st) = tokio::time::timeout(Duration::from_secs(60), tunnel_for_test(&url, "tok123", opts)).await.expect("tunnel ended");
    hubt.await.unwrap();
    assert_eq!(r, Ok(Some("this computer was removed from Network access".to_string())));
    assert_eq!(st, Status::Connected);
}

#[tokio::test]
async fn opts_are_cleaned() {
    let o = Opts { lan: true, localhost: vec![3000, 22, 3000, 0, 5432, 8080] }.clean();
    assert_eq!(o.localhost, vec![3000, 8080]);
}

/// review 972: the three findings, each against the real tunnel code
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn limits_resets_and_cancels_hold() {
    // an app that accepts and keeps connections, and one that accepts but NEVER reads (a stuck destination)
    let keep = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let keep_port = keep.local_addr().unwrap().port();
    tokio::spawn(async move { let mut held = vec![]; loop { let (s, _) = keep.accept().await.unwrap(); held.push(s); } });
    let stuck = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let stuck_port = stuck.local_addr().unwrap().port();
    let rcvbuf = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
    let rb = rcvbuf.clone();
    tokio::spawn(async move { loop { let (s, _) = stuck.accept().await.unwrap(); rb.lock().unwrap().push(s); } });

    let hub = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://127.0.0.1:{}/vnb/tunnel", hub.local_addr().unwrap().port());
    let hubt = tokio::spawn(async move {
        let (s, _) = hub.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_hdr_async(s, |_: &Request, mut resp: Response| {
            resp.headers_mut().insert("sec-websocket-protocol", HeaderValue::from_static("vnb.v1"));
            Ok(resp)
        }).await.unwrap();
        async fn next(ws: &mut tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>, ms: u64) -> Option<Vec<u8>> {
            loop {
                match tokio::time::timeout(Duration::from_millis(ms), ws.next()).await {
                    Ok(Some(Ok(Message::Binary(b)))) => return Some(b),
                    Ok(Some(Ok(_))) => continue,
                    _ => return None,
                }
            }
        }
        async fn streams(ws: &mut tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>) -> u64 {
            ws.send(j(9, 0, serde_json::json!({ "t": 1 }))).await.unwrap();
            loop {
                let b = next(ws, 3000).await.expect("HBR");
                if b[0] == 10 { return serde_json::from_slice::<serde_json::Value>(&b[5..]).unwrap()["streams"].as_u64().unwrap(); }
            }
        }
        let _hello = next(&mut ws, 3000).await.unwrap();
        // 1. 40 opens at once: exactly 32 admitted, 8 busy
        for sid in 1..=40u32 {
            ws.send(j(1, sid, serde_json::json!({ "host": "localhost", "port": keep_port, "local": true }))).await.unwrap();
        }
        let (mut ok, mut busy) = (0, 0);
        while ok + busy < 40 {
            let b = next(&mut ws, 5000).await.expect("an answer for every open");
            match b[0] {
                2 => ok += 1,
                3 => { assert_eq!(serde_json::from_slice::<serde_json::Value>(&b[5..]).unwrap()["code"], "busy"); busy += 1; }
                _ => {}
            }
        }
        assert_eq!((ok, busy), (32, 8), "the 32-stream limit holds under parallel opens");
        for sid in 1..=40u32 { ws.send(f(6, sid, &[])).await.unwrap(); }
        tokio::time::sleep(Duration::from_millis(300)).await;
        while next(&mut ws, 200).await.is_some() {}
        assert_eq!(streams(&mut ws).await, 0, "RESET frees every slot");
        // 2. a destination that never reads: fill its socket, then RESET: the stream ends at once (not stuck behind the write)
        ws.send(j(1, 100, serde_json::json!({ "host": "localhost", "port": stuck_port, "local": true }))).await.unwrap();
        assert_eq!(next(&mut ws, 3000).await.unwrap()[0], 2);
        let chunk = vec![7u8; 32 * 1024];
        for _ in 0..8 { ws.send(f(4, 100, &chunk)).await.unwrap(); }      // 256 KiB: one full window, far more than the socket buffers hold unread
        tokio::time::sleep(Duration::from_millis(500)).await;
        ws.send(f(7, 100, &(64u32 * 1024).to_be_bytes())).await.unwrap();   // a WINDOW while the write is blocked: handled, no hang
        ws.send(f(6, 100, &[])).await.unwrap();
        let t0 = std::time::Instant::now();
        while next(&mut ws, 100).await.is_some() {}
        assert_eq!(streams(&mut ws).await, 0, "a RESET ends a stream whose destination stopped reading");
        assert!(t0.elapsed() < Duration::from_secs(3));
        // 3. a RESET while the dial runs: never an OPEN_OK (a blackhole address; private, allowed by the org and by consent)
        ws.send(j(1, 200, serde_json::json!({ "host": "10.255.255.1", "port": 443, "priv": ["10.255.255.0/24"], "to": 10000 }))).await.unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
        ws.send(f(6, 200, &[])).await.unwrap();
        let mut got_ok = false;
        while let Some(b) = next(&mut ws, 1500).await { if b[0] == 2 && u32::from_be_bytes([b[1], b[2], b[3], b[4]]) == 200 { got_ok = true; } }
        assert!(!got_ok, "a cancelled dial never completes");
        assert_eq!(streams(&mut ws).await, 0);
        ws.send(j(11, 0, serde_json::json!({ "reason": "revoked" }))).await.unwrap();
        let _ = tokio::time::timeout(Duration::from_secs(3), ws.next()).await;
    });
    let opts = Opts { lan: true, localhost: vec![keep_port, stuck_port] };
    let (r, _) = tokio::time::timeout(Duration::from_secs(60), tunnel_for_test(&url, "tok", opts)).await.expect("tunnel ended");
    hubt.await.unwrap();
    assert!(matches!(r, Ok(Some(_))));
    drop(rcvbuf);
}
