//! The few fields of Android's native crash trace worth a screenshot. The format is protobuf:
//! `system/core/debuggerd/proto/tombstone.proto` in AOSP.
use std::fmt::Write;

enum Value<'a> {
    Number(u64),
    Bytes(&'a [u8]),
}

fn varint(data: &mut &[u8]) -> Option<u64> {
    let mut out = 0u64;
    for shift in (0..64).step_by(7) {
        let (&byte, rest) = data.split_first()?;
        *data = rest;
        out |= u64::from(byte & 0x7f) << shift;
        if byte < 0x80 {
            return Some(out);
        }
    }
    None
}

/// The message's fields, stopping at the first thing that does not parse.
fn fields(mut data: &[u8]) -> impl Iterator<Item = (u64, Value<'_>)> {
    std::iter::from_fn(move || {
        let key = varint(&mut data)?;
        let value = match key & 7 {
            0 => Value::Number(varint(&mut data)?),
            2 => {
                let len = usize::try_from(varint(&mut data)?).ok()?;
                let (bytes, rest) = data.split_at_checked(len)?;
                data = rest;
                Value::Bytes(bytes)
            }
            wire => {
                let len = match wire {
                    1 => 8,
                    5 => 4,
                    _ => return None,
                };
                data = data.get(len..)?;
                Value::Number(0)
            }
        };
        Some((key >> 3, value))
    })
}

fn bytes(data: &[u8], number: u64) -> impl Iterator<Item = &[u8]> {
    fields(data).filter_map(move |(n, v)| match v {
        Value::Bytes(b) if n == number => Some(b),
        _ => None,
    })
}

fn number(data: &[u8], wanted: u64) -> Option<u64> {
    fields(data).find_map(|(n, v)| match v {
        Value::Number(x) if n == wanted => Some(x),
        _ => None,
    })
}

fn text(data: &[u8], number: u64) -> String {
    bytes(data, number).next().map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default()
}

/// Signal, abort message and the crashing thread's call stack. `None` if none of them is there.
pub fn summary(trace: &[u8]) -> Option<String> {
    let mut out = String::new();
    if let Some(signal) = bytes(trace, 10).next() {
        let _ = write!(out, "{} ({})", text(signal, 2), text(signal, 4));
        if number(signal, 8) == Some(1) {
            let _ = write!(out, " at {:#x}", number(signal, 9).unwrap_or(0));
        }
        out.push('\n');
    }
    let abort = text(trace, 14);
    if !abort.is_empty() {
        let _ = writeln!(out, "abort: {abort}");
    }
    let tid = number(trace, 6);
    // `threads` is a map: each entry has the thread id as field 1 and the thread as field 2.
    if let Some(thread) = bytes(trace, 16).find(|e| number(e, 1) == tid).and_then(|e| bytes(e, 2).next()) {
        let _ = writeln!(out, "thread: {}", text(thread, 2));
        for (i, frame) in bytes(thread, 4).take(40).enumerate() {
            let file = text(frame, 6);
            let file = file.rsplit('/').next().unwrap_or_default();
            let pc = number(frame, 1).unwrap_or(0);
            let _ = writeln!(out, "#{i:02} {file} {pc:#x} {}", text(frame, 4));
        }
    }
    (!out.is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn num(field: u8, v: u8) -> Vec<u8> {
        vec![field << 3, v]
    }

    fn msg(field: u32, body: &[u8]) -> Vec<u8> {
        let mut key = (field << 3) | 2;
        let mut out = Vec::new();
        while key >= 0x80 {
            out.push((key as u8 & 0x7f) | 0x80);
            key >>= 7;
        }
        out.push(key as u8);
        out.push(body.len() as u8);
        out.extend_from_slice(body);
        out
    }

    #[test]
    fn reads_the_crashing_thread_only() {
        let signal = [msg(2, b"SIGSEGV"), msg(4, b"SEGV_MAPERR"), num(8, 1), num(9, 16)].concat();
        let frame = [num(1, 32), msg(4, b"vkCreatePipeline"), msg(6, b"/vendor/lib64/hw/vulkan.so")].concat();
        let thread = |name: &[u8], frame: &[u8]| [msg(2, name), msg(4, frame)].concat();
        let other = [num(1, 1), msg(2, &thread(b"other", &[]))].concat();
        let crashed = [num(1, 7), msg(2, &thread(b"main", &frame))].concat();
        let trace = [num(6, 7), msg(10, &signal), msg(16, &other), msg(16, &crashed)].concat();
        assert_eq!(summary(&trace).unwrap(), "SIGSEGV (SEGV_MAPERR) at 0x10\nthread: main\n#00 vulkan.so 0x20 vkCreatePipeline\n");
    }

    #[test]
    fn hostile_input_does_not_panic() {
        for data in [&[0xffu8; 40][..], &[0x52, 0xff, 0x01], &[0x09, 1], b"not protobuf"] {
            let _ = summary(data);
        }
    }
}
