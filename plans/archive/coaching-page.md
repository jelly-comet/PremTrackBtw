# Coaching page: a profile form that writes your coaching notes

Today the notes are a card at the bottom of Preferences → AI Models that
opens the knowledge folder. Full reviews read every `.md`/`.txt` file there
(`knowledge::reference`). This moves them to a tab of their own, with a form
that writes `my-profile.md` for you, prefilled from your stats and with an
optional draft from the local model.

## Phases

### Phase 1: the profile and its Markdown (cli crate)
Verified when: `cargo test -p cs2-cli profile` passes.
Files to touch: `crates/cli/src/profile.rs` (new), `crates/cli/src/lib.rs`

#### Step 1.1: Profile, saved answers, Markdown (Size: S)
- Acceptance criteria:
  - `Profile` holds: roles (from the game guide's roles), how you queue
    (solo / with friends / a set team), per map you play: played or not and
    your usual spots on T and on CT, what you're working on (up to 3 lines),
    strengths (up to 3), free notes.
  - Answers are saved to `profile.toml` in the data folder (outside the
    knowledge folder, so reviews don't read it twice); `to_markdown()`
    writes `knowledge/my-profile.md` with a heading per section, empty
    sections left out.
  - Saving notices when `my-profile.md` was edited by hand since the app
    last wrote it (a hash kept in `profile.toml`), so the page can ask
    before overwriting.
- Verification command: `cargo test -p cs2-cli profile`
- Test seams: `Profile::to_markdown`, `save_to`/`load_from` with a temp dir
- Blocked by: none

#### Step 1.2: Prefill from stats (Size: S)
- Acceptance criteria:
  - `prefill(store, steamid)` gives: maps you played, most played first;
    a role guess from plain facts (AWP share of kills → AWPer; opening
    duels per round well above the lobby → Entry fragger; many clutches →
    Closer); working on = your two weakest skill areas (`skills::families`),
    strengths = your two strongest, as words.
  - Fills only empty fields: what you typed is never replaced.
  - No numbers in what it writes: a review's check flags any number that
    isn't in the match's facts, so notes must not carry stats.
- Verification command: `cargo test -p cs2-cli profile`
- Test seams: `prefill` on a store built in the test, as `skills.rs` tests do
- Blocked by: 1.1

### Phase 2: the AI draft (cli + coach)
Verified when: tests pass, and on this machine "Suggest with AI" fills the
form with the default model.
Files to touch: `crates/cli/src/profile.rs`

#### Step 2.1: Draft with the local model (Size: M)
- Acceptance criteria:
  - `draft(engine, facts)` loads the default model (as reviews do: loaded
    for the one answer, then freed) and has it answer a JSON schema:
    roles (enum of the guide's roles), working on and strengths (short
    sentences, `maxLength`), each with a one-line reason.
  - The prompt gets the stats as facts (skill-area verdicts, opening duels,
    AWP and clutch shares, per-map and per-side win rates) plus the game
    guide's role descriptions; the answer is checked for numbers and they
    are dropped.
  - Builds without the `ai` feature say why it can't run (`NO_LLAMA`).
- Verification command: `cargo test -p cs2-cli profile` (schema, prompt,
  parsing; the model run itself is checked by hand)
- Test seams: prompt and schema builders; parsing a canned answer
- Blocked by: 1.2

### Phase 3: the Coaching tab (gnome crate)
Verified when: the app shows the tab; save writes `my-profile.md`; a full
review afterwards reads it; Preferences no longer has the notes card.
Files to touch: `crates/gnome/src/pages/coaching.rs` (new),
`crates/gnome/src/pages/mod.rs`, `crates/gnome/src/main.rs` (TABS),
`crates/gnome/src/data.rs`, `crates/gnome/src/preferences.rs`

#### Step 3.1: The form page (Size: M)
- Acceptance criteria:
  - A "Coaching" tab after Compare: groups for Your role, Maps (an
    expander row per map with T and CT spot entries), Working on,
    Strengths, Notes (multi-line); a Save button and a preview of the
    Markdown it will write.
  - Opens with the saved answers, the stats prefill filling empty fields.
  - A "Your other notes" group lists the other files in the knowledge
    folder, with Open Folder.
- Verification command: `cargo build -p prem-track-gui` and the app run by hand
- Test seams: none new (GTK); logic stays in Phase 1–2
- Blocked by: 1.2

#### Step 3.2: "Suggest with AI" and the Preferences card (Size: S)
- Acceptance criteria:
  - The button runs the draft on a background thread with a spinner, as the
    match page's AI review does; it fills the fields, and you edit before
    saving. Without a model it is off, saying where to download one.
  - The Preferences notes card is replaced by a row that opens the tab.
- Verification command: the app run by hand, with the default model
- Blocked by: 2.1, 3.1

## Decision log
| Decision | Chosen option | Why |
| --- | --- | --- |
| Where | Main sidebar tab "Coaching" | Your call |
| Shape | One profile form, editable later | Your call |
| Model help | Stats prefill + AI draft button | Your call |
| Answers stored | `profile.toml` in the data folder | Re-editing needs the answers, not parsing Markdown back |
| Numbers | None in generated notes | Reviews flag numbers not in the match's facts |

## Not yet specified
- Phase 3: the tab's icon; using `document-edit-symbolic` unless a drawn one is wanted.

## Always / Never
- Always: one `my-profile.md`; your other note files untouched.
- Never: overwrite a hand-edited `my-profile.md` without asking; per-player
  profiles (the knowledge folder is shared by all players today); a CLI
  command for the form.

## Progress
| Phase | Status |
| --- | --- |
| 1 | done |
| 2 | done |
| 3 | done |

## Execution record (2026-12-21)
- Shipped as planned: `crates/cli/src/profile.rs` (profile, Markdown, saved
  answers with hand-edit check, stats prefill, AI draft), `knowledge::roles`
  and `knowledge::guide_maps`, the Coaching tab
  (`crates/gnome/src/pages/coaching.rs`), and the Preferences row that opens it.
- Deviations: prefill runs by itself only on a first visit (nothing saved
  yet); after that it runs from a "Fill From My Stats" button, so a field
  you cleared on purpose isn't filled again behind your back. Map spots are
  prefilled too, from where your kills and deaths happen most on each side.
- Verification: `cargo test -p prem-track-btw -p prem-track-gui` (9 new
  tests), clippy clean. By hand in a sandboxed data folder on a virtual X11
  display: the tab, the prefill, editing, "Suggest With AI" with Gemma 4 12B
  (about 20 s), Save, the overwrite question after a hand edit, and the
  Preferences row. GTK's Broadway backend crashed in its own server
  (`decode_nodes` assertion) when the suggestions arrived; X11 showed no
  problem.
