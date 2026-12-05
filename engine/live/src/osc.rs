//! Just enough OSC 1.0 for the Live device: messages with int, float, string
//! and blob arguments, and bundles (whose messages are read in order).

/// One OSC argument.
#[derive(Clone, Debug, PartialEq)]
pub enum Arg {
    Int(i32),
    Float(f32),
    Str(String),
    Blob(Vec<u8>),
    Long(i64),
    Double(f64),
}

impl Arg {
    /// The argument as a number, if it is one.
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Arg::Int(v) => Some(f64::from(*v)),
            Arg::Float(v) => Some(f64::from(*v)),
            Arg::Long(v) => Some(*v as f64),
            Arg::Double(v) => Some(*v),
            _ => None,
        }
    }

    /// The argument as text, if it is a string.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Arg::Str(s) => Some(s),
            _ => None,
        }
    }
}

/// One OSC message.
#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub address: String,
    pub args: Vec<Arg>,
}

fn pad(out: &mut Vec<u8>) {
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
}

fn put_str(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(s.as_bytes());
    out.push(0);
    pad(out);
}

/// Encode a message.
pub fn encode(msg: &Message) -> Vec<u8> {
    let mut out = Vec::new();
    put_str(&mut out, &msg.address);
    let mut tags = String::from(",");
    for a in &msg.args {
        tags.push(match a {
            Arg::Int(_) => 'i',
            Arg::Float(_) => 'f',
            Arg::Str(_) => 's',
            Arg::Blob(_) => 'b',
            Arg::Long(_) => 'h',
            Arg::Double(_) => 'd',
        });
    }
    put_str(&mut out, &tags);
    for a in &msg.args {
        match a {
            Arg::Int(v) => out.extend_from_slice(&v.to_be_bytes()),
            Arg::Float(v) => out.extend_from_slice(&v.to_be_bytes()),
            Arg::Long(v) => out.extend_from_slice(&v.to_be_bytes()),
            Arg::Double(v) => out.extend_from_slice(&v.to_be_bytes()),
            Arg::Str(s) => put_str(&mut out, s),
            Arg::Blob(b) => {
                out.extend_from_slice(&(b.len() as i32).to_be_bytes());
                out.extend_from_slice(b);
                pad(&mut out);
            }
        }
    }
    out
}

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(n)?;
        let s = self.data.get(self.at..end)?;
        self.at = end;
        Some(s)
    }
    fn word(&mut self) -> Option<[u8; 4]> {
        self.take(4).map(|s| [s[0], s[1], s[2], s[3]])
    }
    fn dword(&mut self) -> Option<[u8; 8]> {
        let s = self.take(8)?;
        let mut w = [0u8; 8];
        w.copy_from_slice(s);
        Some(w)
    }
    fn string(&mut self) -> Option<String> {
        let rest = self.data.get(self.at..)?;
        let len = rest.iter().position(|b| *b == 0)?;
        let s = String::from_utf8_lossy(&rest[..len]).into_owned();
        self.at += (len + 4) & !3;
        (self.at <= self.data.len()).then_some(s)
    }
}

/// Decode a packet: one message, or every message of a bundle (nested
/// bundles included). Malformed data gives what could be read before it.
pub fn decode(packet: &[u8]) -> Vec<Message> {
    let mut out = Vec::new();
    decode_into(packet, &mut out, 0);
    out
}

fn decode_into(packet: &[u8], out: &mut Vec<Message>, depth: u32) {
    if depth > 8 {
        return;
    }
    if packet.starts_with(b"#bundle\0") {
        let mut r = Reader { data: packet, at: 16 };
        while let Some(size) = r.word().map(i32::from_be_bytes) {
            let Some(elem) = usize::try_from(size).ok().and_then(|n| r.take(n)) else { return };
            decode_into(elem, out, depth + 1);
        }
        return;
    }
    if let Some(m) = decode_message(packet) {
        out.push(m);
    }
}

fn decode_message(packet: &[u8]) -> Option<Message> {
    let mut r = Reader { data: packet, at: 0 };
    let address = r.string()?;
    if !address.starts_with('/') {
        return None;
    }
    // A message without a type tag string has no arguments (old senders).
    let tags = if r.at < packet.len() { r.string()? } else { ",".into() };
    let mut args = Vec::new();
    for t in tags.chars().skip(1) {
        let a = match t {
            'i' => Arg::Int(i32::from_be_bytes(r.word()?)),
            'f' => Arg::Float(f32::from_be_bytes(r.word()?)),
            'h' => Arg::Long(i64::from_be_bytes(r.dword()?)),
            'd' => Arg::Double(f64::from_be_bytes(r.dword()?)),
            's' | 'S' => Arg::Str(r.string()?),
            'b' => {
                let n = usize::try_from(i32::from_be_bytes(r.word()?)).ok()?;
                let b = r.take(n)?.to_vec();
                r.at = (r.at + 3) & !3;
                Arg::Blob(b)
            }
            'T' => Arg::Int(1),
            'F' | 'N' | 'I' => Arg::Int(0),
            't' => {
                r.dword()?;
                continue;
            }
            _ => return None,
        };
        args.push(a);
    }
    Some(Message { address, args })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let m = Message {
            address: "/rb/song".into(),
            args: vec![Arg::Str("{\"tempo\":120}".into()), Arg::Int(-3), Arg::Float(1.5), Arg::Blob(vec![1, 2, 3])],
        };
        let bytes = encode(&m);
        assert_eq!(bytes.len() % 4, 0);
        assert_eq!(decode(&bytes), vec![m]);
    }

    #[test]
    fn bundles_are_unpacked() {
        let a = encode(&Message { address: "/a".into(), args: vec![Arg::Int(1)] });
        let b = encode(&Message { address: "/b".into(), args: vec![] });
        let mut p = b"#bundle\0".to_vec();
        p.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 1]);
        for m in [&a, &b] {
            p.extend_from_slice(&(m.len() as i32).to_be_bytes());
            p.extend_from_slice(m);
        }
        let got = decode(&p);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].address, "/a");
        assert_eq!(got[1].address, "/b");
    }

    #[test]
    fn garbage_is_ignored() {
        assert!(decode(b"").is_empty());
        assert!(decode(b"not osc").is_empty());
        assert!(decode(&[b'/', b'x', 0, 0, b',', b'i', 0, 0, 1]).is_empty());
    }
}
