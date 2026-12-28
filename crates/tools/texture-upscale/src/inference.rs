//! Studio owns the verified weights, disc and pack. The child sees only bytes.
use anyhow::{Context, Result, bail, ensure};
use std::{
    io::BufReader,
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::Mutex,
};
use texture_upscale_wire::{self as wire, Kind, Shape};

#[derive(Default)]
pub struct ModelControl {
    input: Mutex<Option<ChildStdin>>,
}

impl ModelControl {
    /// The caller sets its stop flag first. A writer already sending a
    /// request checks that flag again as soon as it releases the pipe.
    pub fn cancel(&self) {
        if let Ok(mut input) = self.input.try_lock()
            && let Some(input) = input.as_mut()
        {
            let _ = wire::send(input, Kind::Cancel, &[]);
        }
    }

    fn send(&self, kind: Kind, parts: &[&[u8]], stop: &dyn Fn() -> bool) -> Result<()> {
        {
            let mut input = self.input.lock().unwrap_or_else(|e| e.into_inner());
            ensure!(!stop(), "Stopped");
            let input = input.as_mut().context("The model input pipe closed")?;
            wire::send(input, kind, parts).context("Sending to the model process")?;
        }
        if stop() {
            self.cancel();
            bail!("Stopped");
        }
        Ok(())
    }
}

pub struct Inference<'a> {
    pub program: &'a dyn Fn() -> Result<PathBuf>,
    pub control: &'a ModelControl,
}

impl<'a> Inference<'a> {
    pub(super) fn load(&self, data: &Path, stop: &dyn Fn() -> bool) -> Result<ModelProcess<'a>> {
        let program = (self.program)()?;
        let weights = super::model::weights(data)?;
        ensure!(!stop(), "Stopped");
        let mut command = Command::new(program);
        command
            .arg("--pipe")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let mut child = command
            .spawn()
            .context("Could not start texture-upscale-run. Run h2 update.")?;
        let out = BufReader::new(child.stdout.take().expect("piped model output"));
        *self.control.input.lock().unwrap_or_else(|e| e.into_inner()) = child.stdin.take();
        let mut process = ModelProcess {
            child,
            out,
            control: self.control,
        };
        process.control.send(Kind::Load, &[&weights], stop)?;
        match process.receive()? {
            (Kind::Loaded, _) => Ok(process),
            (Kind::Error, len) => Err(process.error(len)?),
            _ => bail!("The model process did not confirm loading"),
        }
    }
}

pub(super) struct ModelProcess<'a> {
    child: Child,
    out: BufReader<ChildStdout>,
    control: &'a ModelControl,
}

impl Drop for ModelProcess<'_> {
    fn drop(&mut self) {
        drop(
            self.control
                .input
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take(),
        );
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl ModelProcess<'_> {
    fn receive(&mut self) -> Result<(Kind, usize)> {
        wire::receive(&mut self.out)
            .context("Reading from the model process")?
            .context("The job failed. Try Sharpen or check the disc.")
    }

    fn error(&mut self, len: usize) -> Result<anyhow::Error> {
        let message = String::from_utf8(wire::bytes(&mut self.out, len)?)?;
        Ok(anyhow::Error::msg(message))
    }

    /// The outer error means the helper cannot continue. A refusal keeps
    /// just this image out of the index, as with a CPU filter refusal.
    pub fn run(
        &mut self,
        rgba: &[u8],
        width: u32,
        height: u32,
        scale: u32,
        stop: &dyn Fn() -> bool,
    ) -> Result<Result<Vec<u8>>> {
        let shape = Shape {
            width,
            height,
            scale,
        };
        let (input, output) = shape.sizes()?;
        ensure!(rgba.len() == input, "Wrong model input");
        self.control
            .send(Kind::Infer, &[&shape.encode(), rgba], stop)?;
        loop {
            let (kind, len) = self.receive()?;
            match kind {
                Kind::Progress => continue,
                Kind::Pixels => {
                    ensure!(len == output, "Wrong model output size");
                    return Ok(Ok(wire::bytes(&mut self.out, len)?));
                }
                Kind::Refused => return Ok(Err(self.error(len)?)),
                Kind::Error => return Err(self.error(len)?),
                _ => bail!("Unexpected reply from the model process"),
            }
        }
    }
}
