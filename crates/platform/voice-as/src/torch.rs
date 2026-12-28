//! The tensors of a PyTorch `.pt` file, read as data. Such a file is a zip of
//! raw numbers with a pickle that tells which numbers are which tensor. A
//! pickle is a small program, and running it can run anything. Nothing is
//! run here: a name it calls is kept as a name, the one call that describes a
//! tensor is understood, and any other call is an empty value.
use std::{
    collections::{BTreeMap, HashMap},
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

use anyhow::{Context, Result, bail, ensure};

#[derive(Clone, Debug, PartialEq)]
enum Value {
    None,
    Int(i64),
    Text(String),
    /// Something the pickle would call.
    Name(String),
    List(Vec<Value>),
    Dict(Vec<(Value, Value)>),
    Tensor(Place),
    /// The numbers of a tensor, by their file in the zip, and whether they
    /// are of 16 bits.
    Store(String, bool),
    /// Numbers that are no weights, such as counts.
    Other,
    Mark,
}

/// Where a tensor's numbers are.
#[derive(Clone, Debug, PartialEq)]
struct Place {
    store: String,
    skip: usize,
    shape: Vec<usize>,
    half: bool,
}

/// An open file and what it says it holds.
pub struct Weights {
    file: File,
    /// Each file of the zip: where its bytes begin, and how many they are.
    parts: HashMap<String, (u64, usize)>,
    tensors: BTreeMap<String, Place>,
}

fn u16_at(b: &[u8], at: usize) -> Result<usize> {
    let two = b.get(at..at + 2).context("the zip ends early")?;
    Ok(usize::from(u16::from_le_bytes([two[0], two[1]])))
}
fn u32_at(b: &[u8], at: usize) -> Result<usize> {
    Ok(u16_at(b, at)? | u16_at(b, at + 2)? << 16)
}

/// The files of a zip whose files are stored as they are, by the name after
/// the first folder.
fn zip(file: &mut File) -> Result<HashMap<String, (u64, usize)>> {
    let long = file.seek(SeekFrom::End(0))?;
    let tail = long.min(66_000);
    file.seek(SeekFrom::Start(long - tail))?;
    let mut end = Vec::new();
    file.read_to_end(&mut end)?;
    let at = end
        .windows(4)
        .rposition(|w| w == b"PK\x05\x06")
        .context("not a zip: only what PyTorch 1.6 and later writes can be read")?;
    let (count, size, from) = (
        u16_at(&end, at + 10)?,
        u32_at(&end, at + 12)?,
        u32_at(&end, at + 16)?,
    );
    file.seek(SeekFrom::Start(from as u64))?;
    let mut list = vec![0; size];
    file.read_exact(&mut list)?;
    let mut parts = HashMap::new();
    let mut p = 0;
    for _ in 0..count {
        ensure!(list.get(p..p + 4) == Some(b"PK\x01\x02"), "a broken zip");
        ensure!(u16_at(&list, p + 10)? == 0, "a packed file in the zip");
        let (size, name, extra, note, local) = (
            u32_at(&list, p + 24)?,
            u16_at(&list, p + 28)?,
            u16_at(&list, p + 30)?,
            u16_at(&list, p + 32)?,
            u32_at(&list, p + 42)?,
        );
        ensure!(size < u32::MAX as usize, "a file of 4 GB or more");
        let full = list.get(p + 46..p + 46 + name).context("a broken zip")?;
        let full = std::str::from_utf8(full)?;
        let short = full.split_once('/').map_or(full, |(_, s)| s).to_string();
        let mut head = [0; 30];
        file.seek(SeekFrom::Start(local as u64))?;
        file.read_exact(&mut head)?;
        let begin = local + 30 + u16_at(&head, 26)? + u16_at(&head, 28)?;
        parts.insert(short, (begin as u64, size));
        p += 46 + name + extra + note;
    }
    Ok(parts)
}

/// What the pickle would build. A dictionary that is fetched again from its
/// memory is the empty one that was put there, which no weights do.
fn pickle(b: &[u8]) -> Result<Value> {
    let mut stack: Vec<Value> = Vec::new();
    let mut memo: HashMap<usize, Value> = HashMap::new();
    let mut p = 0;
    let take = |p: &mut usize, n: usize| -> Result<&[u8]> {
        let part = b.get(*p..*p + n).context("the pickle ends early")?;
        *p += n;
        Ok(part)
    };
    fn pop(stack: &mut Vec<Value>) -> Result<Value> {
        stack.pop().context("the pickle takes what is not there")
    }
    fn marked(stack: &mut Vec<Value>) -> Result<Vec<Value>> {
        let at = stack
            .iter()
            .rposition(|v| *v == Value::Mark)
            .context("the pickle has no mark")?;
        let got = stack.split_off(at + 1);
        stack.pop();
        Ok(got)
    }
    fn put(stack: &mut [Value], pairs: Vec<Value>) {
        // Where it would set a field of something unknown, nothing is kept.
        if let Some(Value::Dict(d)) = stack.last_mut() {
            let mut pairs = pairs.into_iter();
            while let (Some(k), Some(v)) = (pairs.next(), pairs.next()) {
                d.push((k, v));
            }
        }
    }
    loop {
        let op = take(&mut p, 1)?[0];
        match op {
            0x80 => drop(take(&mut p, 1)?),
            b'.' => return pop(&mut stack),
            b'}' => stack.push(Value::Dict(vec![])),
            b']' | b')' => stack.push(Value::List(vec![])),
            b'(' => stack.push(Value::Mark),
            b'N' => stack.push(Value::None),
            0x88 => stack.push(Value::Int(1)),
            0x89 => stack.push(Value::Int(0)),
            b'K' => stack.push(Value::Int(take(&mut p, 1)?[0].into())),
            b'M' => stack.push(Value::Int(u16_at(take(&mut p, 2)?, 0)? as i64)),
            b'J' => {
                let four = u32_at(take(&mut p, 4)?, 0)? as u32;
                stack.push(Value::Int((four as i32).into()));
            }
            0x8a => {
                let n = take(&mut p, 1)?[0].into();
                let bytes = take(&mut p, n)?;
                ensure!(n <= 8, "a number of {n} bytes");
                let less = bytes.last().is_some_and(|b| b & 0x80 != 0);
                let mut whole = if less { [0xff; 8] } else { [0; 8] };
                whole[..n].copy_from_slice(bytes);
                stack.push(Value::Int(i64::from_le_bytes(whole)));
            }
            // A number with a fraction: only settings have them.
            b'G' => {
                take(&mut p, 8)?;
                stack.push(Value::None);
            }
            b'X' => {
                let n = u32_at(take(&mut p, 4)?, 0)?;
                let text = std::str::from_utf8(take(&mut p, n)?)?;
                stack.push(Value::Text(text.into()));
            }
            b'c' => {
                let mut name = Vec::new();
                for _ in 0..2 {
                    let rest = &b[p..];
                    let n = rest
                        .iter()
                        .position(|c| *c == b'\n')
                        .context("a name with no end")?;
                    name.push(std::str::from_utf8(&rest[..n])?);
                    p += n + 1;
                }
                stack.push(Value::Name(name.join(".")));
            }
            b'q' | b'r' => {
                let at = match op {
                    b'q' => take(&mut p, 1)?[0].into(),
                    _ => u32_at(take(&mut p, 4)?, 0)?,
                };
                memo.insert(at, stack.last().context("nothing to keep")?.clone());
            }
            b'h' | b'j' => {
                let at = match op {
                    b'h' => take(&mut p, 1)?[0].into(),
                    _ => u32_at(take(&mut p, 4)?, 0)?,
                };
                stack.push(memo.get(&at).context("nothing was kept there")?.clone());
            }
            0x85..=0x87 => {
                let n = usize::from(op - 0x84);
                ensure!(stack.len() >= n, "the pickle takes what is not there");
                let got = stack.split_off(stack.len() - n);
                stack.push(Value::List(got));
            }
            b't' => {
                let got = marked(&mut stack)?;
                stack.push(Value::List(got));
            }
            b'a' | b'e' => {
                let got = match op {
                    b'a' => vec![pop(&mut stack)?],
                    _ => marked(&mut stack)?,
                };
                if let Some(Value::List(l)) = stack.last_mut() {
                    l.extend(got);
                }
            }
            b's' => {
                let v = pop(&mut stack)?;
                let k = pop(&mut stack)?;
                put(&mut stack, vec![k, v]);
            }
            b'u' => {
                let got = marked(&mut stack)?;
                put(&mut stack, got);
            }
            // The state of an object: a dictionary's own fields.
            b'b' => drop(pop(&mut stack)?),
            b'Q' => {
                let Value::List(l) = pop(&mut stack)? else {
                    bail!("a store that is not described")
                };
                let [Value::Text(what), Value::Name(kind), Value::Text(key), ..] = &l[..] else {
                    bail!("a store that is not described")
                };
                ensure!(what == "storage", "expected numbers, got {what}");
                stack.push(match kind.as_str() {
                    "torch.FloatStorage" => Value::Store(key.clone(), false),
                    "torch.HalfStorage" => Value::Store(key.clone(), true),
                    "torch.LongStorage" | "torch.IntStorage" | "torch.BoolStorage" => Value::Other,
                    _ => bail!("expected numbers of 16 or 32 bits, got {kind}"),
                });
            }
            b'R' => {
                let args = pop(&mut stack)?;
                let call = pop(&mut stack)?;
                stack.push(called(&call, args)?);
            }
            // An object of some kind, which only training settings have: empty.
            0x81 => {
                pop(&mut stack)?;
                pop(&mut stack)?;
                stack.push(Value::None);
            }
            _ => bail!("the pickle has a step {op:#04x} that no weights need"),
        }
    }
}

/// What a call would give, without making it.
fn called(call: &Value, args: Value) -> Result<Value> {
    let (Value::Name(name), Value::List(args)) = (call, args) else {
        return Ok(Value::None);
    };
    match name.as_str() {
        "collections.OrderedDict" => Ok(Value::Dict(vec![])),
        "torch._utils._rebuild_tensor_v2" if args.first() == Some(&Value::Other) => Ok(Value::None),
        "torch._utils._rebuild_tensor_v2" => {
            let [
                Value::Store(store, half),
                Value::Int(skip),
                Value::List(shape),
                Value::List(stride),
                ..,
            ] = &args[..]
            else {
                bail!("a tensor that is not described")
            };
            let whole = |l: &[Value]| -> Result<Vec<usize>> {
                l.iter()
                    .map(|v| match v {
                        Value::Int(n) => Ok(usize::try_from(*n)?),
                        _ => bail!("a size that is no number"),
                    })
                    .collect()
            };
            let (shape, stride) = (whole(shape)?, whole(stride)?);
            let mut step = 1;
            for (n, s) in shape.iter().zip(&stride).rev() {
                ensure!(*n < 2 || *s == step, "a tensor that is not in one piece");
                step *= n;
            }
            Ok(Value::Tensor(Place {
                store: store.clone(),
                skip: usize::try_from(*skip)?,
                shape,
                half: *half,
            }))
        }
        _ => Ok(Value::None),
    }
}

/// Every tensor under `v`, by the names of what it is in.
fn gather(v: Value, name: &str, out: &mut BTreeMap<String, Place>) {
    match v {
        Value::Tensor(t) => drop(out.insert(name.into(), t)),
        Value::Dict(d) => {
            for (k, v) in d {
                if let Value::Text(k) = k {
                    let full = if name.is_empty() {
                        k
                    } else {
                        format!("{name}.{k}")
                    };
                    gather(v, &full, out);
                }
            }
        }
        _ => {}
    }
}

/// A number of 16 bits as one of 32.
fn whole(x: u16) -> f32 {
    let sign = if x & 0x8000 == 0 { 1. } else { -1. };
    let (high, low) = (i32::from(x >> 10 & 31), f32::from(x & 0x3ff) / 1_024.);
    sign * match high {
        0 => low * 2_f32.powi(-14),
        31 if low == 0. => f32::INFINITY,
        31 => f32::NAN,
        _ => (1. + low) * 2_f32.powi(high - 15),
    }
}

impl Weights {
    pub fn open(path: &Path) -> Result<Self> {
        let of = || format!("reading {}", path.display());
        let mut file = File::open(path).with_context(of)?;
        let parts = zip(&mut file).with_context(of)?;
        let (from, size) = *parts.get("data.pkl").context("it holds no weights")?;
        ensure!(size < 1 << 26, "a pickle of {size} bytes");
        let mut bytes = vec![0; size];
        file.seek(SeekFrom::Start(from))?;
        file.read_exact(&mut bytes)?;
        let mut tensors = BTreeMap::new();
        gather(pickle(&bytes).with_context(of)?, "", &mut tensors);
        ensure!(!tensors.is_empty(), "{} holds no tensors", path.display());
        Ok(Self {
            file,
            parts,
            tensors,
        })
    }

    /// The names of all tensors, those of a dictionary after its own name.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.tensors.keys().map(String::as_str)
    }

    pub fn read(&mut self, name: &str) -> Result<(Vec<usize>, Vec<f32>)> {
        let place = self
            .tensors
            .get(name)
            .with_context(|| format!("no tensor {name}"))?;
        let count: usize = place.shape.iter().product();
        let (from, size) = *self
            .parts
            .get(&format!("data/{}", place.store))
            .with_context(|| format!("the numbers of {name} are not there"))?;
        let each = if place.half { 2 } else { 4 };
        ensure!((place.skip + count) * each <= size, "{name} is cut short");
        let mut bytes = vec![0; count * each];
        self.file
            .seek(SeekFrom::Start(from + (place.skip * each) as u64))?;
        self.file.read_exact(&mut bytes)?;
        let numbers = if place.half {
            let two = bytes.chunks_exact(2);
            two.map(|x| whole(u16::from_le_bytes([x[0], x[1]])))
                .collect()
        } else {
            let four = bytes.chunks_exact(4);
            four.map(|x| f32::from_le_bytes([x[0], x[1], x[2], x[3]]))
                .collect()
        };
        Ok((place.shape.clone(), numbers))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `{"g": OrderedDict([("w", tensor)])}` with what follows the store.
    fn weights(kind: &str, stride: u8) -> Vec<u8> {
        let mut b = b"\x80\x02}q\x00X\x01\x00\x00\x00gccollections\nOrderedDict\n)R(".to_vec();
        b.extend(b"X\x01\x00\x00\x00wctorch._utils\n_rebuild_tensor_v2\n((");
        b.extend(format!("X\x07\0\0\0storagectorch\n{kind}\nX\x01\0\0\x005").bytes());
        b.extend(b"X\x03\0\0\0cpuK\x06tQK\x02K\x02K\x02\x86K");
        b.push(stride);
        b.extend(b"K\x01\x86\x89ccollections\nOrderedDict\n)RtRus.");
        b
    }

    #[test]
    fn a_tensor_is_found_by_its_names() {
        let mut out = BTreeMap::new();
        gather(pickle(&weights("FloatStorage", 2)).unwrap(), "", &mut out);
        let want = Place {
            store: "5".into(),
            skip: 2,
            shape: vec![2, 2],
            half: false,
        };
        assert_eq!(out, BTreeMap::from([("g.w".into(), want)]));
    }

    #[test]
    fn numbers_of_16_bits_are_read_and_counts_left_out() {
        let mut out = BTreeMap::new();
        gather(pickle(&weights("HalfStorage", 2)).unwrap(), "", &mut out);
        assert!(out["g.w"].half);
        out.clear();
        gather(pickle(&weights("LongStorage", 2)).unwrap(), "", &mut out);
        assert!(out.is_empty());
        let got = [0x3c00, 0xc000, 0x3555, 0x0001, 0x7bff, 0].map(whole);
        assert_eq!(got[..2], [1., -2.]);
        assert!((got[2] - 1. / 3.).abs() < 1e-4);
        assert_eq!(got[3..], [2_f32.powi(-24), 65_504., 0.]);
    }

    #[test]
    fn what_is_not_plain_weights_is_refused() {
        assert!(pickle(&weights("FloatStorage", 7)).is_err());
        assert!(pickle(&weights("QUInt8Storage", 2)).is_err());
        assert!(pickle(b"\x80\x02i").is_err());
        assert!(pickle(b"\x80\x02").is_err());
    }

    #[test]
    fn a_call_is_never_made() {
        // What a hostile file does: system("true").
        let got = pickle(b"\x80\x02cposix\nsystem\nX\x04\0\0\0true\x85R.").unwrap();
        assert_eq!(got, Value::None);
        // The same as an object that is made and then told its state.
        let got = pickle(b"\x80\x02cposix\nsystem\n)\x81}X\x01\0\0\0aK\x01sb.").unwrap();
        assert_eq!(got, Value::None);
    }
}
