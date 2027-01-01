[package]
name = "funkot_player"
edition = "v0.13.3"
version = "0.1.0"

[dependencies]
ael = { path = ".gen/ael" }
packs = { path = ".gen/packs" }

[ael]
# Not part of the shipped player: build configuration, maintenance scripts and proofs.
ignore = [
    "src/vite-env.d.ts",
    "vite.config.ts",
    "playwright.config.mjs",
    "playwright.contract.config.mjs",
    "svelte.config.js",
    "src-tauri/build.rs",
    "shell/build.rs",
    "scripts/**",
    "verification/**",
]
