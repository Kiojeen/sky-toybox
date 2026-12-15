//! Runs vertex shaders on the processor, to learn where in the world a draw's vertices are.
//!
//! The game moves its vertices in many ways: bones, wind, waves, cards that face the camera. To
//! show them as they were, the same shader is run over the same data here; where the camera put a
//! vertex on the screen then tells where it was in the world. Many vertices go through each step
//! together, which makes it fast enough to follow a running game.

mod compile;
mod maths;
mod module;
mod run;

#[cfg(test)]
mod tests;

pub use compile::{Port, Where};
pub use module::half;
pub use run::{LANES, Machine};

use anyhow::Result;

/// A vertex shader ready to run.
pub struct Shader {
    program: compile::Program,
}

impl Shader {
    /// `constants`: the specialisation constants the pipeline sets.
    pub fn new(code: &[u32], constants: &[(u32, u32)]) -> Result<Self> {
        let module = module::Module::read(code, constants)?;
        Ok(Self { program: compile::compile(&module)? })
    }

    pub fn inputs(&self) -> &[Port] {
        &self.program.inputs
    }

    pub fn outputs(&self) -> &[Port] {
        &self.program.outputs
    }

    /// The blocks it reads, in the order [`Machine::run`] wants them.
    pub fn blocks(&self) -> &[Where] {
        &self.program.blocks
    }

    /// It moves vertices by a texture, which is taken as empty here.
    pub fn samples(&self) -> bool {
        self.program.samples
    }

    pub fn machine(&self) -> Machine<'_> {
        Machine::new(&self.program)
    }
}
