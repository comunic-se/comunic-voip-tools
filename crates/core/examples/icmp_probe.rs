use comunic_core::net::icmp::{echo, Options};
fn main() {
    let ip = std::env::args().nth(1).unwrap_or("127.0.0.1".into()).parse().unwrap();
    for ttl in 1..=4 {
        println!("ttl {ttl}: {:?}", echo(ip, Options { ttl, ..Default::default() }));
    }
}
