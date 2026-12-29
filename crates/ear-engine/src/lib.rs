//! Compilation du patch en graphe exécutable, DSP, temps réel.
//!
//! Règle absolue dans le thread audio : ni allocation, ni verrou, ni E/S.
//!
//! 1. [`compile`] transforme un [`ear_patch::Patch`] en [`CompiledGraph`],
//!    hors du thread audio.
//! 2. [`EngineHandle::set_patch`] le transmet à l'[`Engine`] par une file
//!    sans verrou. Le moteur reprend l'état des nœuds conservés, fond
//!    l'ancien graphe vers le nouveau, puis rend l'ancien pour qu'il soit
//!    libéré hors du thread audio.
//! 3. [`EngineHandle::set_param`] change un paramètre sans recompiler.

mod cue;
mod dsp;
mod effects;
mod engine;
mod flatten;
mod graph;
mod instrument;
mod listen;
mod meters;
mod midi;
mod modules;
mod percussion;
mod render;
mod samples;
mod soundtrack;
mod surround;
mod timeline;

pub use dsp::MAX_BLOCK;
pub use ear_patch::Playhead;
pub use engine::{Engine, EngineError, EngineHandle, Transport, engine};
pub use flatten::{FlatId, flat_id, flat_id_at};
pub use graph::{CompiledGraph, compile, compile_with};
pub use listen::{InputFeed, InputTap, audio_input};
pub use meters::{
    HEARD_SLOTS, METER_SLOTS, MeterBank, MeterLayout, PATTERN_SLOTS, RECORD_FRAMES, RECORD_SLOTS,
    SCOPE_POINTS, SCOPE_SLOTS, meter_layout,
};
pub use midi::{MidiAction, MidiEvent, MidiMessage};
pub use render::{
    NoteEvent, RenderError, render, render_recorder, render_song, render_stereo, render_surround,
    render_to_wav, render_with, write_wav, write_wav_channels,
};
pub use samples::{SampleCache, SampleData, load_wav};
pub use surround::CHANNELS as SURROUND_CHANNELS;
