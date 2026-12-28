use std::fs::File;
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use anyhow::{Context, Result, bail};

use crate::{Codec, Pixels, Quality, Settings, Stereo, Stop};

pub(super) struct Writer {
    settings: Settings,
    video: Option<Process>,
    pipe: Option<ChildStdin>,
    audio: Option<BufWriter<File>>,
    dir: PathBuf,
    audio_bytes: Vec<u8>,
}

impl Writer {
    pub(super) fn open(dir: &Path, settings: Settings) -> Result<Self> {
        let audio = settings
            .sound
            .then(|| File::create(dir.join("sound.f32")).map(BufWriter::new))
            .transpose()?;
        Ok(Self {
            settings,
            video: None,
            pipe: None,
            audio,
            dir: dir.into(),
            audio_bytes: Vec::new(),
        })
    }

    fn start(&mut self, stop: &Stop) -> Result<()> {
        let (width, height) = (self.settings.width, self.settings.height);
        let (even_width, even_height) = self.settings.encoded_size();
        let pixels = match self.settings.pixels {
            Pixels::Rgba => "rgba",
            Pixels::Bgra => "bgra",
        };
        let preset = match self.settings.quality {
            Quality::Quick => "ultrafast",
            Quality::Best => "medium",
        };
        let mut command = command();
        command.args([
            "-f", "rawvideo", "-pixel_format", pixels,
            "-video_size", &format!("{width}x{height}"),
            "-framerate", &self.settings.fps.to_string(),
            "-i", "pipe:0", "-map", "0:v:0", "-an",
            "-vf", &format!(
                "pad={even_width}:{even_height},scale=out_color_matrix=bt709:out_range=tv,format=yuv420p,setparams=range=limited:color_primaries=bt709:color_trc=bt709:colorspace=bt709"
            ),
            "-color_range", "tv", "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709",
            "-b:v", &self.settings.bitrate().to_string(),
            "-g", &(2 * self.settings.fps).to_string(),
            "-preset", preset,
        ]);
        match self.settings.codec {
            Codec::H264 => {
                command.args(["-c:v", "libx264"]);
            }
            Codec::Hevc => {
                command.args(["-c:v", "libx265", "-tag:v", "hvc1"]);
            }
        }
        let (video, pipe) = Process::start(
            command,
            &self.dir.join("video.log"),
            true,
            &self.dir.join("video.mp4"),
            stop,
        )?;
        self.video = Some(video);
        self.pipe = pipe;
        Ok(())
    }

    pub(super) fn push(
        &mut self,
        _: u64,
        pixels: &[u8],
        audio: &[Stereo],
        stop: &Stop,
    ) -> Result<()> {
        if self.video.is_none() {
            self.start(stop)?;
        }
        let pipe = self
            .pipe
            .as_mut()
            .context("ffmpeg did not open its picture input.")?;
        if let Err(error) = pipe.write_all(pixels) {
            drop(self.pipe.take());
            self.video.as_mut().expect("started above").wait(stop)?;
            return Err(error).context("Sending a picture to ffmpeg.");
        }
        if let Some(output) = &mut self.audio {
            self.audio_bytes.clear();
            self.audio_bytes.extend(
                audio
                    .iter()
                    .flatten()
                    .flat_map(|sample| sample.to_le_bytes()),
            );
            output
                .write_all(&self.audio_bytes)
                .context("Staging the stereo sound for ffmpeg.")?;
        }
        stop.check()
    }

    pub(super) fn finish(&mut self, dir: &Path, _: u64, stop: &Stop) -> Result<PathBuf> {
        drop(self.pipe.take());
        let video = dir.join("video.mp4");
        self.video
            .as_mut()
            .context("ffmpeg received no pictures.")?
            .wait(stop)?;
        let Some(mut audio) = self.audio.take() else {
            return Ok(video);
        };
        audio.flush()?;
        drop(audio);
        let mut mux = command();
        mux.arg("-i")
            .arg(video)
            .args(["-f", "f32le", "-ar", "48000", "-ac", "2", "-i"])
            .arg(dir.join("sound.f32"))
            .args([
                "-map", "0:v:0", "-map", "1:a:0", "-c:v", "copy", "-c:a", "aac", "-b:a", "192k",
            ]);
        if self.settings.codec == Codec::Hevc {
            mux.args(["-tag:v", "hvc1"]);
        }
        let output = dir.join("with-sound.mp4");
        let (mut mux, _) = Process::start(mux, &dir.join("sound.log"), false, &output, stop)?;
        mux.wait(stop)?;
        Ok(output)
    }
}

fn command() -> Command {
    let mut command = Command::new("ffmpeg");
    command.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-n"]);
    command
}

struct Process {
    child: Arc<Mutex<Child>>,
    end_watch: mpsc::Sender<()>,
    watch: Option<JoinHandle<()>>,
    log: PathBuf,
}

impl Process {
    fn start(
        mut command: Command,
        log: &Path,
        pipe: bool,
        path: &Path,
        stop: &Stop,
    ) -> Result<(Self, Option<ChildStdin>)> {
        stop.check()?;
        command
            .args(["-movflags", "+faststart+write_colr", "-f", "mp4"])
            .arg(path)
            .stdin(if pipe { Stdio::piped() } else { Stdio::null() })
            .stdout(Stdio::null())
            .stderr(File::create(log)?);
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                bail!(
                    "ffmpeg is missing. Install ffmpeg with AAC and the selected video encoder (libx264 or libx265) and put it on PATH."
                );
            }
            Err(error) => return Err(error).context("Starting ffmpeg."),
        };
        let input = child.stdin.take();
        let child = Arc::new(Mutex::new(child));
        let (end_watch, end) = mpsc::channel();
        let mut process = Self {
            child: child.clone(),
            end_watch,
            watch: None,
            log: log.into(),
        };
        let stop = stop.clone();
        // Keep cancellation responsive even when the worker is blocked in a
        // full input pipe. Killing this child closes the pipe on every host.
        process.watch = Some(
            thread::Builder::new()
                .name("video-ffmpeg-stop".into())
                .spawn(move || {
                    while let Err(mpsc::RecvTimeoutError::Timeout) =
                        end.recv_timeout(Duration::from_millis(20))
                    {
                        if stop.requested() {
                            let _ = child.lock().unwrap_or_else(|e| e.into_inner()).kill();
                            break;
                        }
                    }
                })?,
        );
        Ok((process, input))
    }

    fn wait(&mut self, stop: &Stop) -> Result<()> {
        loop {
            stop.check()?;
            let status = self
                .child
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .try_wait()?;
            if let Some(status) = status {
                return check_status(status, &self.log);
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.end_watch.send(());
        if let Some(watch) = self.watch.take() {
            let _ = watch.join();
        }
        let mut child = self.child.lock().unwrap_or_else(|e| e.into_inner());
        if !matches!(child.try_wait(), Ok(Some(_))) {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn check_status(status: ExitStatus, path: &Path) -> Result<()> {
    if status.success() {
        return Ok(());
    }
    let mut tail = Vec::new();
    if let Ok(file) = File::open(path).and_then(|mut file| {
        file.seek(SeekFrom::Start(file.metadata()?.len().saturating_sub(8192)))?;
        Ok(file)
    }) {
        let _ = file.take(8192).read_to_end(&mut tail);
    }
    let details = String::from_utf8_lossy(&tail);
    bail!(
        "ffmpeg could not make the MP4 ({status}). {}",
        details.trim()
    );
}
