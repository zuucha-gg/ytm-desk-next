use crate::{catalog::Song, playback::Command};
use std::{
    io::{BufRead, BufReader, Write},
    os::windows::process::CommandExt,
    path::Path,
    process::{Child, ChildStdin, Command as ProcessCommand, Stdio},
    sync::mpsc::{self, Receiver},
};

pub(crate) struct MediaBridge {
    child: Child,
    input: ChildStdin,
    buttons: Receiver<Command>,
    last: String,
}

impl MediaBridge {
    pub(crate) fn open(tools: &Path) -> Option<Self> {
        let mut child = ProcessCommand::new(tools.join("YtmMedia.exe"))
            .creation_flags(0x08000000)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let input = child.stdin.take()?;
        let output = child.stdout.take()?;
        let (sender, buttons) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                let command = match line.as_str() {
                    "play" => Command::Resume,
                    "pause" | "stop" => Command::Pause,
                    "next" => Command::Next,
                    "previous" => Command::Previous,
                    _ => continue,
                };
                if sender.send(command).is_err() {
                    break;
                }
            }
        });
        Some(Self {
            child,
            input,
            buttons,
            last: String::new(),
        })
    }

    pub(crate) fn next_button(&self) -> Option<Command> {
        self.buttons.try_recv().ok()
    }

    pub(crate) fn update(&mut self, song: Option<&Song>, local: Option<&str>, playing: bool) {
        let row = if song.is_some() || local.is_some() {
            let title = song
                .map(|track| track.title.as_str())
                .or(local)
                .unwrap_or_default();
            let artist = song
                .map(|track| crate::lyrics::artist_name(&track.detail))
                .unwrap_or_default();
            format!(
                "{}\t{}\t{}",
                if playing { "playing" } else { "paused" },
                clean(title),
                clean(artist)
            )
        } else {
            "closed\t\t".to_owned()
        };
        if row != self.last
            && writeln!(self.input, "{row}")
                .and_then(|()| self.input.flush())
                .is_ok()
        {
            self.last = row;
        }
    }
}

impl Drop for MediaBridge {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn clean(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(250).collect()
}
