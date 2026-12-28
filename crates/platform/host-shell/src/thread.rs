//! Where the calling thread stands when others want the processor.
//!
//! A thread it starts afterwards has a place of its own: each says for
//! itself.

/// A worker's place behind the window and whatever else the user runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// Any core that is free, after everything a person waits for.
    Low,
    /// Behind everything on the machine, its disk as well: on an Apple
    /// processor the small cores alone.
    Behind,
}

/// Puts the calling thread in `place`. It may be called again with the other.
pub fn stand(place: Place) {
    sys::stand(place);
}

#[cfg(target_os = "macos")]
mod sys {
    use super::Place;

    /// A quality of service, which the scheduler and the disk both follow.
    pub(super) fn stand(place: Place) {
        let class = match place {
            Place::Low => libc::qos_class_t::QOS_CLASS_UTILITY,
            Place::Behind => libc::qos_class_t::QOS_CLASS_BACKGROUND,
        };
        // SAFETY: it sets the calling thread's own class; 0 is no offset in it.
        unsafe { libc::pthread_set_qos_class_self_np(class, 0) };
    }
}

#[cfg(target_os = "linux")]
mod sys {
    use super::Place;

    /// A thread that was made nicer may not go back without a right the user
    /// lacks, so both places are one.
    pub(super) fn stand(_: Place) {
        const NICE: libc::c_int = 15;
        // SAFETY: on Linux a thread's id names that thread alone.
        unsafe { libc::setpriority(libc::PRIO_PROCESS, libc::gettid() as libc::id_t, NICE) };
    }
}

#[cfg(windows)]
mod sys {
    use super::Place;
    use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_IDLE, THREAD_PRIORITY_LOWEST};

    pub(super) fn stand(place: Place) {
        let to = match place {
            Place::Low => THREAD_PRIORITY_LOWEST,
            Place::Behind => THREAD_PRIORITY_IDLE,
        };
        // SAFETY: the pseudo handle is the calling thread's.
        unsafe { SetThreadPriority(GetCurrentThread(), to) };
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
mod sys {
    pub(super) fn stand(_: super::Place) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Down and up again, on a thread of the test's own.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_thread_moves_between_its_places() {
        unsafe extern "C" {
            fn qos_class_self() -> libc::c_uint;
        }
        let classes = std::thread::spawn(|| {
            [Place::Behind, Place::Low, Place::Behind].map(|place| {
                stand(place);
                // SAFETY: it reads the calling thread's own class.
                unsafe { qos_class_self() }
            })
        });
        assert_eq!(classes.join().unwrap(), [0x09, 0x11, 0x09]);
    }

    #[test]
    fn every_platform_takes_both() {
        std::thread::spawn(|| [Place::Low, Place::Behind].map(stand)).join().unwrap();
    }
}
