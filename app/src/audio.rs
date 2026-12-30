//! Plays a sound file, and knows how far it is.

use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Player, Source};
use std::path::Path;
use std::time::Duration;
use virtmus_core::Result;

/// What can be played, by the ends of the file names.
pub const EXTENSIONS: &[&str] = &[
    "mp3", "m4a", "mp4", "wav", "aif", "aiff", "flac", "ogg", "oga",
];

/// The loudspeakers. Stays open between songs.
pub struct Speakers(MixerDeviceSink);

pub struct Audio {
    player: Player,
    /// Where in the file it started, in seconds.
    from: f32,
    /// Not every file tells.
    pub length: Option<f32>,
}

type Sound = Decoder<std::io::BufReader<std::fs::File>>;

pub fn read(file: &Path) -> Result<Sound> {
    let fail = |e: String| format!("Can't play {}: {e}", file.display());
    let opened = std::fs::File::open(file).map_err(|e| fail(e.to_string()))?;
    Decoder::try_from(opened).map_err(|e| fail(e.to_string()))
}

impl Speakers {
    pub fn open() -> Result<Self> {
        let mut sink = DeviceSinkBuilder::open_default_sink()
            .map_err(|e| format!("Can't play sound: {e}"))?;
        sink.log_on_drop(false);
        Ok(Self(sink))
    }

    /// Get a file ready to play from this time on.
    pub fn load(&self, file: &Path, from: f32) -> Result<Audio> {
        let mut sound = read(file)?;
        let length = sound.total_duration().map(|d| d.as_secs_f32());
        // Not with the player, which waits for the loudspeakers. That could
        // take forever if they are gone.
        let start = Duration::from_secs_f32(from);
        let from = match sound.try_seek(start) {
            Ok(()) => from,
            Err(_) if from == 0.0 => from,
            Err(e) => {
                eprintln!("Can't start {} at {from} s: {e}", file.display());
                sound = read(file)?;
                0.0
            }
        };
        let player = Player::connect_new(self.0.mixer());
        player.pause();
        player.append(sound);
        Ok(Audio {
            player,
            from,
            length,
        })
    }
}

impl Audio {
    pub fn play(&self) {
        self.player.play();
    }

    pub fn pause(&self) {
        self.player.pause();
    }

    pub fn is_paused(&self) -> bool {
        self.player.is_paused()
    }

    /// Seconds from the start of the file.
    pub fn time(&self) -> f32 {
        self.from + self.player.get_pos().as_secs_f32()
    }

    pub fn is_over(&self) -> bool {
        self.player.empty()
    }
}
