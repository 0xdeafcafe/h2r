//! Run inference with the weights and padded RGBA supplied by Studio.
mod model;

use anyhow::{Result, bail, ensure};
use std::{
    io::{self, BufReader, Read, Write},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};
use texture_upscale_wire::{self as wire, Kind, Shape};

enum Request {
    Load(Vec<u8>),
    Infer(Shape, Vec<u8>),
}

fn request(input: &mut impl Read, kind: Kind, len: usize) -> io::Result<Request> {
    match kind {
        Kind::Load => Ok(Request::Load(wire::bytes(input, len)?)),
        Kind::Infer => {
            if len < Shape::HEADER {
                return Err(wire::invalid("Missing model dimensions"));
            }
            let shape = Shape::read(&mut *input)?;
            let (bytes, _) = shape.sizes()?;
            if len != Shape::HEADER + bytes {
                return Err(wire::invalid("Wrong model input size"));
            }
            Ok(Request::Infer(shape, wire::bytes(input, bytes)?))
        }
        _ => Err(wire::invalid("Expected an inference request")),
    }
}

fn read_requests(requests: mpsc::SyncSender<io::Result<Request>>, cancelled: &AtomicBool) {
    let mut input = BufReader::new(io::stdin().lock());
    loop {
        let item = match wire::receive(&mut input) {
            // The pipe belongs to Studio. Exit even if the GPU is blocked.
            Ok(None) => std::process::exit(0),
            Ok(Some((Kind::Cancel, _))) => {
                cancelled.store(true, Ordering::Release);
                continue;
            }
            Ok(Some((kind, len))) => request(&mut input, kind, len),
            Err(error) => Err(error),
        };
        if let Err(error) = &item {
            if error.kind() == io::ErrorKind::UnexpectedEof {
                std::process::exit(0);
            }
            cancelled.store(true, Ordering::Release);
        }
        let failed = item.is_err();
        if requests.send(item).is_err() || failed {
            return;
        }
    }
}

fn serve(
    requests: mpsc::Receiver<io::Result<Request>>,
    stopped: &AtomicBool,
    out: &mut impl Write,
) -> Result<()> {
    let Request::Load(weights) = requests.recv()?? else {
        bail!("Load the model before requesting inference");
    };
    let stop = || stopped.load(Ordering::Acquire);
    ensure!(!stop(), "Stopped");
    let model = model::Model::load(weights)?;
    ensure!(!stop(), "Stopped");
    wire::send(&mut *out, Kind::Loaded, &[])?;
    for request in requests {
        let Request::Infer(shape, rgba) = request? else {
            bail!("The inference model is already loaded");
        };
        ensure!(!stop(), "Stopped");
        let mut tile = || Ok(wire::send(&mut *out, Kind::Progress, &[])?);
        let result = model.run(
            &rgba,
            shape.width,
            shape.height,
            shape.scale,
            &stop,
            &mut tile,
        );
        ensure!(!stop(), "Stopped");
        match result {
            Ok(pixels) => wire::send(&mut *out, Kind::Pixels, &[&pixels])?,
            Err(error) => wire::send(&mut *out, Kind::Refused, &[format!("{error:#}").as_bytes()])?,
        }
    }
    Ok(())
}

fn main() -> Result<()> {
    match std::env::args_os()
        .nth(1)
        .as_deref()
        .and_then(std::ffi::OsStr::to_str)
    {
        Some("--help" | "-h") => {
            println!(
                "texture-upscale-run\nRuns local texture inference over private Studio pipes."
            );
            return Ok(());
        }
        Some("--pipe") => {}
        _ => bail!("Run from Studio, or use --help"),
    }
    let cancelled = Arc::new(AtomicBool::new(false));
    let reader_cancel = Arc::clone(&cancelled);
    let (writer, reader) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("studio-inference-pipe".into())
        .spawn(move || read_requests(writer, &reader_cancel))?;
    let mut out = io::stdout().lock();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        serve(reader, &cancelled, &mut out)
    }))
    .unwrap_or_else(|_| {
        Err(anyhow::anyhow!(
            "The job failed. Try Sharpen or check the disc."
        ))
    });
    if let Err(error) = result {
        wire::send(&mut out, Kind::Error, &[format!("{error:#}").as_bytes()])?;
    }
    Ok(())
}
