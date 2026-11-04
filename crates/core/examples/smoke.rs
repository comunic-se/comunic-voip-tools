use comunic_core::net::*;
use comunic_core::Cancel;
use std::time::Duration;
fn main() {
    let what = std::env::args().nth(1).unwrap_or_default();
    match what.as_str() {
        "adapters" => {
            let l = adapters::list();
            for a in &l {
                println!(
                    "{} [{}] up={} def={} mac={:?} vendor={:?} ip={:?} gw={:?} dns={:?} mtu={:?} speed={:?}",
                    a.name,
                    a.kind_label,
                    a.up,
                    a.is_default,
                    a.mac,
                    a.vendor,
                    a.ipv4,
                    a.gateway,
                    a.dns,
                    a.mtu,
                    a.speed_mbps
                );
            }
            for w in adapters::warnings(&l) {
                println!("! {:?} {}", w.level, w.title);
            }
        }
        "status" => println!("{:#?}", status::local()),
        "internet" => println!("{:#?}", internet::check()),
        "public" => println!("{:?}", status::public_ip()),
        "nat" => println!("{:#?}", stun::nat_test()),
        "cgnat" => println!("{:#?}", cgnat::detect(None)),
        "alg" => println!("{:#?}", sipalg::detect()),
        "scan" => scanner::scan(&std::env::args().nth(2).unwrap(), &Cancel::new(), |e| match e {
            scanner::ScanEvent::Progress { .. } => {}
            e => println!("{}", serde_json::to_string(&e).unwrap()),
        }),
        "mtr" => {
            let c = Cancel::new();
            let c2 = c.clone();
            let mut n = 0;
            mtr::run("1.1.1.1".parse().unwrap(), 30, Duration::from_millis(500), &c, |s| {
                n += 1;
                if n == 6 {
                    for h in &s.hops {
                        println!(
                            "{:>2} {:?} loss {:.0}% avg {:?}",
                            h.ttl,
                            h.addr,
                            h.loss_pct,
                            h.avg_ms.map(|x| x.round())
                        );
                    }
                    for f in &s.findings {
                        println!("=> {:?} {}", f.level, f.title);
                    }
                    c2.cancel();
                }
            });
        }
        "speed" => println!("{:#?}", speed::run(&Cancel::new(), Duration::from_secs(3), |_| {})),
        "conns" => {
            let l = connections::list().unwrap();
            for c in l.iter().take(8) {
                println!("{:?}", c);
            }
            println!("total {}", l.len());
        }
        "routes" => {
            for r in routes::table() {
                println!("{:?}", r);
            }
            println!("{:?}", routes::route_to("1.1.1.1"));
        }
        "mtu" => println!("{:#?}", mtu::check(&std::env::args().nth(2).unwrap_or("192.0.2.1".into()))),
        "ports" => ports::scan(
            &std::env::args().nth(2).unwrap(),
            &std::env::args().nth(3).unwrap(),
            &Cancel::new(),
            |e| println!("{}", serde_json::to_string(&e).unwrap()),
        ),
        "dns" => println!(
            "{:#?}",
            dns::query(
                std::env::args().nth(2).unwrap().parse().unwrap(),
                "google.com",
                dns::RType::A,
                Duration::from_secs(2)
            )
        ),
        "wifi" => println!("{:#?}", wifi::survey()),
        _ => {}
    }
}
