//! What the Vulkan layer and the app say to each other, and the local channel they say it over.
//!
//! The app asks, the layer answers, one question at a time:
//!
//! 1. The layer connects and sends [`Hello`].
//! 2. The app sends an [`Ask`]: which shaders' draws it wants to hear about, and which buffers
//!    and textures of earlier answers it wants to see.
//! 3. The layer watches one frame and answers with a [`Scene`] (what was drawn, with what), any
//!    number of [`Content`]s, and [`Done`].
//!
//! Nothing is read while nobody asks. Every message says how long it is and which version of
//! this format it is written in; both sides check each count before they believe it.
//!
//! * [`wire`]: bytes to numbers and back.
//! * [`message`]: the messages.
//! * [`channel`]: a Unix socket in the user's own folder, or a named pipe on Windows.
//! * [`probe`]: which few texels stand for a texture, so both sides compare the same ones.

pub mod channel;
pub mod message;
pub mod probe;
pub mod wire;

pub use message::{
    Ask, Attribute, Binding, Block, Bound, BufferSlice, Content, Done, Draw, Hello, ImageAsk, ImageInfo, Message, Pass, Pipeline, Resource, Scene,
    VertexBinding, Which,
};

/// The variable that switches the layer on, in the game's launch options.
pub const SWITCH: &str = "TOYBOX_LIVE";
/// Replaces the place of the channel; for tests.
pub const CHANNEL_OVERRIDE: &str = "TOYBOX_LIVE_CHANNEL";

/// Names a shader by its code: FNV-1a over the SPIR-V words, so a file of the game's and a module
/// the game has made from it get the same number.
pub fn shader_hash(code: &[u32]) -> u64 {
    code.iter().fold(0xcbf2_9ce4_8422_2325, |h, w| (h ^ u64::from(*w)).wrapping_mul(0x0000_0100_0000_01b3))
}

/// The same for the bytes of a file; `None` when it is not SPIR-V.
pub fn shader_file_hash(bytes: &[u8]) -> Option<u64> {
    const SPIRV: u32 = 0x0723_0203;
    let words = bytes.as_chunks::<4>().0;
    if !bytes.len().is_multiple_of(4) || words.first().map(|w| u32::from_le_bytes(*w)) != Some(SPIRV) {
        return None;
    }
    Some(words.iter().fold(0xcbf2_9ce4_8422_2325, |h, w| (h ^ u64::from(u32::from_le_bytes(*w))).wrapping_mul(0x0000_0100_0000_01b3)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shader_has_one_name_as_words_and_as_bytes() {
        let code = [0x0723_0203u32, 0x0001_0500, 7, 42, 0];
        let bytes: Vec<u8> = code.iter().flat_map(|w| w.to_le_bytes()).collect();
        assert_eq!(shader_file_hash(&bytes), Some(shader_hash(&code)));
        assert_eq!(shader_file_hash(&bytes[..7]), None);
        assert_eq!(shader_file_hash(b"not a shader"), None);
    }
}
