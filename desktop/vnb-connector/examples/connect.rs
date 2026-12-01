//! Card 1071 interop check (test/vnb_app_interop.test.ts): pair with a code, then run the app's connector until killed.
//!   cargo run --example connect -- <crew url> <pairing code> <localhost port>
use std::sync::Arc;
use vnb_connector::{register, Connector, Opts};

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (server, code, port) = (a[1].clone(), a[2].clone(), a[3].parse::<u16>().unwrap());
    let cred = tokio::task::spawn_blocking(move || register(&server, &code, "Interop box")).await.unwrap().expect("register");
    println!("paired {}", cred.device);
    let c = Connector::start(cred, Opts { lan: false, localhost: vec![port] }, Arc::new(|_| {}));
    loop {
        println!("status {:?}", c.status());
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    }
}
