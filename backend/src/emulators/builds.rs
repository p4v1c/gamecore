//! Which file an `install` block means today.

/// Folders GameCore never uses: 12 000 of its 14 800 files. The last eight are icon themes of another menu
/// than its own; RetroArch makes the first three again, empty.
pub const RETROARCH_UNUSED: &[&str] = &[
    "database", "shaders", "overlays", "systematic", "dot-art", "automatic", "flatux", "retrosystem", "daite",
    "flatui", "pixel",
];
