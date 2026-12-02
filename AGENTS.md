# Working on TelluDeck

- Read README.md, ROADMAP.md and the relevant page in docs/wiki before changing model assumptions or source data.
- Keep the first milestone dependency-free at the Rust crate level. macOS system frameworks provide native presentation. Discuss any additional runtime before adding it.
- Keep Cargo output in a task-specific temporary directory during verification. Keep generated packs, animation exports and transient QA captures outside the repository unless they are intentional release assets.
- Keep observed, reconstructed and simulated values traceable to their inputs, units, source and algorithm version. Update model documentation and the reference fixture when an interpretation or numerical contract changes.
- Run `cargo test --locked --offline` and the affected CLI or MCP workflow. For visual changes, inspect the native window and close the instance opened for review.
- Use SemVer tags and the changelog for releases. The wiki source is in docs/wiki.
