// Which of a tab's dev-server ports speak TLS (vite with https, say): a TLS
// ClientHello on this Mac's loopback, a few hundred ms at most, never the
// network. Certificates aren't checked, nor is the handshake finished: a
// ServerHello back is enough to say TLS answers.
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::time::{Duration, Instant};

fn random(n: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(n);
    while out.len() < n {
        let mut h = RandomState::new().build_hasher();
        h.write_usize(out.len());
        out.extend_from_slice(&h.finish().to_le_bytes());
    }
    out.truncate(n);
    out
}

fn u16be(v: usize) -> [u8; 2] {
    [(v >> 8) as u8, v as u8]
}

fn ext(out: &mut Vec<u8>, kind: u16, body: &[u8]) {
    out.extend_from_slice(&kind.to_be_bytes());
    out.extend_from_slice(&u16be(body.len()));
    out.extend_from_slice(body);
}

/// A ClientHello offering TLS 1.3 and 1.2, for "localhost".
fn client_hello() -> Vec<u8> {
    let host = b"localhost";
    let mut exts = Vec::new();
    let mut sni = Vec::new();
    sni.extend_from_slice(&u16be(host.len() + 3));
    sni.push(0);
    sni.extend_from_slice(&u16be(host.len()));
    sni.extend_from_slice(host);
    ext(&mut exts, 0x0000, &sni);
    ext(&mut exts, 0x000a, &[0, 6, 0x00, 0x1d, 0x00, 0x17, 0x00, 0x18]); // x25519, P-256, P-384
    ext(&mut exts, 0x000b, &[1, 0]); // uncompressed points
    let sigs: [u16; 8] = [0x0403, 0x0804, 0x0401, 0x0503, 0x0805, 0x0501, 0x0806, 0x0601];
    let mut sig = u16be(sigs.len() * 2).to_vec();
    for s in sigs {
        sig.extend_from_slice(&s.to_be_bytes());
    }
    ext(&mut exts, 0x000d, &sig);
    ext(&mut exts, 0x002b, &[4, 0x03, 0x04, 0x03, 0x03]); // TLS 1.3, 1.2
    ext(&mut exts, 0x002d, &[1, 1]); // psk_dhe_ke
    let mut share = u16be(36).to_vec();
    share.extend_from_slice(&[0x00, 0x1d, 0, 32]);
    share.extend_from_slice(&random(32));
    ext(&mut exts, 0x0033, &share);

    let mut hello = vec![0x03, 0x03];
    hello.extend_from_slice(&random(32));
    hello.push(32);
    hello.extend_from_slice(&random(32));
    let suites: [u16; 9] = [0x1301, 0x1302, 0x1303, 0xc02b, 0xc02f, 0xc02c, 0xc030, 0xcca9, 0xcca8];
    hello.extend_from_slice(&u16be(suites.len() * 2));
    for s in suites {
        hello.extend_from_slice(&s.to_be_bytes());
    }
    hello.extend_from_slice(&[1, 0]);
    hello.extend_from_slice(&u16be(exts.len()));
    hello.extend_from_slice(&exts);

    let mut hs = vec![0x01, (hello.len() >> 16) as u8, (hello.len() >> 8) as u8, hello.len() as u8];
    hs.extend_from_slice(&hello);
    let mut rec = vec![0x16, 0x03, 0x01];
    rec.extend_from_slice(&u16be(hs.len()));
    rec.extend_from_slice(&hs);
    rec
}

fn handshake(ip: IpAddr, port: u16, ms: u64) -> bool {
    let start = Instant::now();
    let limit = Duration::from_millis(ms);
    let Ok(mut s) = TcpStream::connect_timeout(&SocketAddr::new(ip, port), limit) else { return false };
    let _ = s.set_nodelay(true);
    if s.set_write_timeout(Some(limit)).is_err() || s.write_all(&client_hello()).is_err() {
        return false;
    }
    let mut got = [0u8; 6];
    let mut n = 0;
    while n < got.len() {
        let left = limit.saturating_sub(start.elapsed());
        if left.is_zero() || s.set_read_timeout(Some(left)).is_err() {
            return false;
        }
        match s.read(&mut got[n..]) {
            Ok(0) | Err(_) => return false,
            Ok(k) => n += k,
        }
    }
    // A handshake record whose first message is a ServerHello.
    got[0] == 0x16 && got[1] == 0x03 && got[5] == 0x02
}

/// The ports (of ports) that answered TLS on 127.0.0.1 or ::1, within
/// timeout ms in all.
pub fn tls_ports(ports: &[i64], timeout: u64) -> Vec<i64> {
    let ok: Vec<bool> = std::thread::scope(|sc| {
        let hs: Vec<_> = ports
            .iter()
            .map(|&p| {
                sc.spawn(move || {
                    let Ok(port) = u16::try_from(p) else { return false };
                    // Both addresses at once: a port costs one timeout at most.
                    std::thread::scope(|s2| {
                        let v6 = s2.spawn(move || handshake(IpAddr::V6(Ipv6Addr::LOCALHOST), port, timeout));
                        let v4 = handshake(IpAddr::V4(Ipv4Addr::LOCALHOST), port, timeout);
                        v6.join().unwrap_or(false) || v4
                    })
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap_or(false)).collect()
    });
    ports.iter().zip(ok).filter(|(_, ok)| *ok).map(|(p, _)| *p).collect()
}
