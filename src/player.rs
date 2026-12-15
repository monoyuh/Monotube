use std::process::{Child, Command};
use std::time::{Duration, Instant};

pub struct Player {
    child: Option<Child>,
    pub active: bool,
    pub simulated: bool,
    pub stream_url: Option<String>,
    started_at: Instant,
    paused_at: Option<Instant>,
    accumulated: Duration,
    pub duration_secs: u64,
    pub speed: f32,
}

impl Player {
    pub fn new() -> Self {
        Player {
            child: None,
            active: false,
            simulated: false,
            stream_url: None,
            started_at: Instant::now(),
            paused_at: None,
            accumulated: Duration::ZERO,
            duration_secs: 0,
            speed: 1.0,
        }
    }

    pub fn play(&mut self, url: &str, duration_secs: u64) {
        self.stop();
        self.active = true;
        self.stream_url = Some(url.to_string());
        self.duration_secs = duration_secs;
        self.started_at = Instant::now();
        self.accumulated = Duration::ZERO;
        self.paused_at = None;
        let args = [
            "--no-video",
            "--no-terminal",
            "--really-quiet",
            "--audio-display=no",
            "--cache=yes",
            "--force-window=no",
            url,
        ];
        for bin in ["mpv", "ffplay"] {
            let mut cmd = Command::new(bin);
            if bin == "ffplay" {
                cmd.args(["-nodisp", "-autoexit", "-loglevel", "quiet", url]);
            } else {
                cmd.args(args);
            }
            if let Ok(child) = cmd.spawn() {
                self.child = Some(child);
                self.simulated = false;
                return;
            }
        }
        self.simulated = true;
    }

    pub fn stop(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        self.active = false;
        self.paused_at = None;
        self.accumulated = Duration::ZERO;
        self.simulated = false;
    }

    pub fn paused(&self) -> bool {
        self.paused_at.is_some()
    }

    pub fn toggle_pause(&mut self) {
        if !self.active {
            return;
        }
        if let Some(p) = self.paused_at.take() {
            self.accumulated += p.duration_since(self.started_at);
            self.started_at = Instant::now();
        } else {
            self.paused_at = Some(Instant::now());
        }
    }

    pub fn tick(&mut self) {
        if let Some(child) = self.child.as_mut() {
            if let Ok(Some(_)) = child.try_wait() {
                self.child = None;
                self.active = false;
            }
        } else if self.active && self.simulated {
            if self.position_secs() >= self.duration_secs as f64 && self.duration_secs > 0 {
                self.active = false;
            }
        }
    }

    pub fn position_secs(&self) -> f64 {
        let mut t = self.accumulated;
        if self.paused_at.is_none() {
            t += self.started_at.elapsed();
        }
        t.as_secs_f64() * self.speed as f64
    }

    pub fn progress(&self) -> f64 {
        if self.duration_secs == 0 {
            0.0
        } else {
            (self.position_secs() / self.duration_secs as f64).clamp(0.0, 1.0)
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.stop();
    }
}
