//! A source that is played by hand.

/// Something that makes sound by itself while the stream is open, such as an instrument. It is
/// heard on top of the decks and takes the app's volume.
///
/// Everything here runs in the audio callback: nothing may allocate, lock, wait or free.
pub trait Live: Send {
    /// The device's rate, told before anything else and again when it changes.
    fn set_rate(&mut self, rate: u32);

    /// Takes what is waiting while no stream is open, so that [`Live::sounding`] is right.
    fn settle(&mut self);

    /// Adds the next frames. The first is heard at `heard`, in the nanoseconds of
    /// [`super::Player::now`].
    fn add(&mut self, out: &mut [[f32; 2]], heard: u64);

    /// Has something to say, now or soon. The stream is closed a while after this ends.
    fn sounding(&self) -> bool;
}
