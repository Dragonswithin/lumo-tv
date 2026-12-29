// SPDX-License-Identifier: GPL-2.0-or-later
// Appended only to the disposable controls variant of media/audio.rs.
// Complete cleanup even if an earlier call failed. Only a successful
// Close proves that the firmware has released the shared descriptions.
fn web_shutdown(
    running: bool,
    started: bool,
    descriptor: Option<u32>,
    mut issue: impl FnMut(&'static str, &[u32], u32) -> Result<()>,
) -> (bool, Result<()>) {
    let mut result = Ok(());
    if running {
        result = issue("Timer_Pause", &[0], 1);
    }
    if started {
        result = result.and(issue("Thal_Audio_Stop", &[PLAYER], 0));
    }
    if let Err(error) = issue("Thal_Audio_Close", &[PLAYER], 0) {
        return (false, Err(error));
    }
    if let Some(at) = descriptor {
        result = result.and(issue("Thal_AVStream_AudioFree", &[at, 0], 1));
    }
    (true, result)
}

impl Audio {
    // A newly opened, zero-based player with the outputs still closed.
    // Session will recheck the lease and timer on later worker turns.
    pub(super) fn web_prime(&mut self, sound: &Sound, turn: Turn) -> Result<()> {
        if self.started || self.running || sound.heard().is_some() {
            return Err(ErrorKind::InvalidData.into());
        }
        turn.expect(&self.chip, "Thal_Audio_Start", &[PLAYER, PCM, 0], 0)?;
        self.started = true;
        turn.expect(&self.chip, "Timer_Unpause", &[0], 1)?;
        self.running = true;
        turn.check()
    }

    pub(super) fn web_release(mut self) -> Result<()> {
        let (closed, result) = web_shutdown(
            self.running,
            self.started,
            self.descriptor,
            |name, args, code| expect(&self.chip, name, args, code),
        );
        if !closed {
            for part in self.description.drain(..) {
                part.retain();
            }
        }
        self.retired = true;
        result
    }
}

#[test]
fn a_new_decoder_requires_a_checked_shutdown() {
    for fail in 0..=4 {
        let mut calls = Vec::new();
        let (released, result) = web_shutdown(true, true, Some(42), |name, _, _| {
            calls.push(name);
            if calls.len() == fail {
                return Err(ErrorKind::Other.into());
            }
            Ok(())
        });
        assert_eq!(released, fail != 3);
        assert_eq!(result.is_ok(), fail == 0);
        assert_eq!(calls[0], "Timer_Pause");
        assert_eq!(calls[1], "Thal_Audio_Stop");
        assert_eq!(calls[2], "Thal_Audio_Close");
        assert_eq!(calls.len(), if released { 4 } else { 3 });
    }
}
