//! Audio playback through AVAudioPlayer (looked up at runtime: objc2's
//! generated bindings don't include it on macOS). One player for the whole
//! app, so starting another recording pauses the previous one.

use std::path::Path;

use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2_foundation::{NSError, NSString, NSURL};

#[link(name = "AVFoundation", kind = "framework")]
unsafe extern "C" {}

/// A loaded audio file. Main-thread only (not Send).
pub struct AudioPlayer {
    obj: Retained<AnyObject>,
}

impl AudioPlayer {
    pub fn open(path: &Path) -> Result<AudioPlayer, String> {
        let cls = AnyClass::get(c"AVAudioPlayer").ok_or("AVAudioPlayer 不可用")?;
        let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
        let mut err: *mut NSError = std::ptr::null_mut();
        // SAFETY: standard alloc/init with an NSError out-parameter.
        let obj: Option<Retained<AnyObject>> = unsafe {
            let alloc: objc2::rc::Allocated<AnyObject> = msg_send![cls, alloc];
            msg_send![alloc, initWithContentsOfURL: &*url, error: &mut err]
        };
        match obj {
            Some(obj) => {
                let _: bool = unsafe { msg_send![&*obj, prepareToPlay] };
                Ok(AudioPlayer { obj })
            }
            None => {
                let msg = if err.is_null() {
                    "无法打开音频".to_string()
                } else {
                    unsafe { (*err).localizedDescription().to_string() }
                };
                Err(format!("无法播放：{msg}"))
            }
        }
    }

    pub fn play(&self) {
        let _: bool = unsafe { msg_send![&*self.obj, play] };
    }
    pub fn pause(&self) {
        let _: () = unsafe { msg_send![&*self.obj, pause] };
    }
    pub fn is_playing(&self) -> bool {
        unsafe { msg_send![&*self.obj, isPlaying] }
    }
    /// Seconds.
    pub fn current_time(&self) -> f64 {
        unsafe { msg_send![&*self.obj, currentTime] }
    }
    pub fn set_current_time(&self, secs: f64) {
        let d = self.duration();
        let t = if d > 0.0 {
            secs.clamp(0.0, d)
        } else {
            secs.max(0.0)
        };
        let _: () = unsafe { msg_send![&*self.obj, setCurrentTime: t] };
    }
    /// Seconds.
    pub fn duration(&self) -> f64 {
        unsafe { msg_send![&*self.obj, duration] }
    }
}
