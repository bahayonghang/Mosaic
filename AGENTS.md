<!-- TRELLIS:START -->
# mini-trellis

This project uses mini-trellis as a memory layer. Working knowledge lives under `.trellis/`:

- `.trellis/spec/` — durable contracts (short markdown; read `index.md` first)
- `.trellis/research/` — cross-task research by recurring question (`<topic>.md`; `README.md` is not a topic)
- `.trellis/workspace/` — per-developer journals

Save project knowledge with `/mini-trellis:remember` (Claude/OpenCode), `/mini-trellis-remember` (Pi/OMP/Kiro/Antigravity/Droid/Trae/MiniMax Code), `$mini-trellis-remember` (Codex/ZCode), or the `mini-trellis-remember` skill (Cursor and DeepSeek Harness). Before proposing a design, changing existing behavior, or answering how this project does something, use the relevant project knowledge. If the current context is insufficient, check `.trellis/index.md` and open the entries that apply. Use `mini-trellis mem recall` when project documents may fill the remaining gap, or `--source history` for original dialogue. If evidence is still insufficient, try one query rewrite grounded in a project term. Stop when the evidence suffices, and skip lookup for unrelated work. Promote lasting boundaries into spec with `mini-trellis-update-spec`.

When the user confirms or corrects a project rule, save it through remember even without an explicit “remember” request, unless they ask not to save. An agreed future policy is recorded as agreed, not implemented. Save findings with evidence that another task can use for a specific decision. Questions, reviews, ordinary edits and unconfirmed proposals need no new record. New installs write notes without an automatic git commit; use `mini-trellis doctor` to check host wiring and `mini-trellis refresh --dry-run` before refreshing assets.

Keep one current rule in the document that already owns it. Preserve conditions with their rules: “when X, do not Y” must not become “never Y.” Unconfirmed scope, exceptions, and implementation choices stay open or are labeled as inference, not added to the contract.

For a confirmed update, use remember to edit the existing topic, verify the saved section once and finish. A journal entry is optional, including in older installations whose stock mini-memory guide required one. For the same event and outcome, link to the original entry as written. For a separate entry requested by the user or a new milestone worth dating, record it and check the entry/index row. Keep status, tests and next steps in the existing plan or report. Complete these authorized steps in the same turn without asking again between writes. Reuse returned file contents while unchanged instead of repeating reads. Journal-only success is not topic success; report partial writes accurately. New notes follow the requested or discussion language; updates preserve the document language.

For a memory-only update, reply with one short sentence linking the actual files updated; expand for conflicts or partial writes. In a development task, include the links briefly with the requested result. Update affected README/docs/spec/research descriptions, including stale implementation status, in the same turn as the code. This maintenance needs no separate remember request or new journal entry.

When recall excerpts already answer the question with source and qualifiers, cite them and stop. Expand only missing context; do not repeat a lookup or fall back to dialogue-only `search` merely to reconfirm sufficient evidence.

Use project knowledge or supply Markdown/text exports when working with earlier ZCode, Kiro, OMP, or MiniMax Code conversations. To organize selected past sessions or supplied exports into project knowledge, use `mini-trellis-session-insight`, update existing documents, and preserve sources.

mini-trellis does not create or drive tasks.

Managed by mini-trellis. Edits outside this block are preserved.
<!-- TRELLIS:END -->

# Mosaic

Mosaic 用来快速给图片打码，包括 JPG 和其他常见图片格式，也包括 PDF。

技术栈：Rust Cargo workspace，桌面端采用 **Host Shell**（`gpui-kit` on `gpui-fast`）嵌入纯 Rust **Embedded NSH Surface**（`nsh-platform-gpui`，关闭 QuickJS），遵循 [DESIGN.md](./DESIGN.md)（`style:native-glass` / `terracotta`）、[GLOSSARY.md](./GLOSSARY.md) 与 [docs/adr/](./docs/adr/)。

Workspace 结构：
- `crates/mosaic-core/` — 无头领域核心、Design Atlas 单源主题令牌、R1 材质表与 Windows 系统探测
- `crates/mosaic-nsh/` — 纯 Rust NSH 共享窄 UI 封装层（封装 `nsh/base`）与嵌入式声明式业务面板
- `crates/mosaic-app/` — GPUI Kit 宿主壳、32px 自绘标题栏、主题投影桥、嵌入 `AppView` 与样式守卫测试

开发和构建命令：

```bash
just help
just dev
just ci
just build
```

等价 Cargo 命令：

```bash
cargo run -p mosaic-app
cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
cargo build --release -p mosaic-app
```

不得假定任何尚未写在本仓库或 `.trellis/spec/` 中的目录布局或编码约定。

## Agent skills

### Issue tracker

Issues and specs are tracked in GitHub Issues (`bahayonghang/Mosaic`) via the `gh` CLI. See `docs/agents/issue-tracker.md`.

### Triage labels

Uses the five canonical triage state labels (`needs-triage`, `needs-info`, `ready-for-agent`, `ready-for-human`, `wontfix`). See `docs/agents/triage-labels.md`.

### Domain docs

Single-context layout (`GLOSSARY.md` and `docs/adr/` at the repo root, created lazily). See `docs/agents/domain.md`.
