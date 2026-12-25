# Contributing to Lumina Music

Thank you for contributing to this 100% Pure Rust open-source music platform!

## Adding a New Music Provider

1. Add a new variant to `ProviderKind` in `src/models.rs`.
2. Create `src/providers/<your_provider>.rs` implementing the `MusicProvider` async trait from `src/providers/mod.rs`.
3. Register the provider in `LuminaApp::trigger_search` in `src/app.rs`.
4. Add its badge colors inside `draw_provider_badge` in `src/theme.rs`.

## Checks Before Opening a PR

```bash
cargo fmt --check
cargo check
```
