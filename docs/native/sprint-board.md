# Sprint board (monday.com)

A board that shows a team's monday.com sprint as a live kanban, edits cards
in place, and starts coding work on a card: a chat with the card's context,
optionally on a new branch named for the card, optionally in its own
worktree. It is a full-page **Sprint** mode when that mode is on the mode
bar, and a Dev tab otherwise; a compact **My sprint** panel lists the
user's own cards beside the code.

It is built on the existing integration (`crates/socode-core/src/integrations/`):
one client, one cache, one project binding. The Inbox uses the same data;
nothing is fetched twice.

## Providers

The board does not know monday.com. It talks to `sprint::SprintTracker`
(the sprint source, its sprints, a sprint's items, the backlog's, moving a
card between them) and to `Tracker` for the card edits (`set_status`,
`set_value`, `set_people`, `set_number`, `set_date`, comments). monday.com
implements both (`integrations/monday/`, sprints in `monday/sprint.rs`);
Linear, GitHub Projects and Jira implement them too. Every provider maps its items
onto the same `WorkItem` and `BoardSchema`, so lanes, cards and the summary
are built once.

A project works from one provider: `.socode/integrations.json` keeps each
provider's binding under its own key (`monday`, ...) and, once more than
one is bound, `tracker` names the one in use
(`ProjectIntegrations::binding`). Files written before there was a choice
have no `tracker` and keep working. Tokens stay per person in the
credential store, one per provider.

## Linear

A Linear team is the board (`integrations/linear/`): its workflow states
are the lanes (backlog, unstarted, started, completed, in Linear's order),
its cycles the sprints and its issues the cards, named by their identifier
(`ENG-123`, which every call takes in place of the issue's id). Issues
become items with the columns a monday board would have (Status, Priority,
Assignee, Estimate, Due date, Labels, Project, Sub-issues and the Cycle
link), so the roles, lanes and summary work unchanged.

- **Board.** One fetch of the team's issues (open ones, and those done in
  the last 120 days; canceled ones are left out) serves every cycle and
  the backlog, through the shared cache. The cycles are cached beside it
  (`cycles-<team>.json`), so the board opens offline too.
- **Sprints.** `SprintSource::LinearCycles { team }`, found without asking
  for any project bound to Linear. A cycle is Completed when Linear
  completed it, Active when Linear says it runs, else by its dates; its
  description is the goal. Cycles that ended more than 180 days ago are
  left out.
- **Edits.** A status is the team's state of that name, the priority one of
  Linear's five, the assignee one person (the first picked), the estimate
  whole points, the due date a day. Moving a card sets its cycle; the
  backlog is the team's issues in no cycle.
- **Branches.** A card's branch is `eng-123-fix-login`, or the Start
  dialog's `<name>/#ENG-123`; both lead pull request write-back to the
  issue, in projects bound to Linear (`Provider::is_item_id`).
- **Sign-in.** The personal API key the Inbox's Linear uses; connecting
  there (or SOCode finding a key it saved before) saves it for the board
  too.

A project is bound to a team in Settings → Integrations (Project board,
Tracker: Linear), saved as `{"linear": {"board": "<team id>", ...}}`.

## GitHub Projects

A GitHub project (the new projects, `ProjectV2`) is the board
(`integrations/github/`). Its fields are the columns: single selects are
status-like (the one titled Status gives the lanes, in the project's
option order; Priority its own), numbers, dates and text keep their kind,
and the iteration field is the sprint link. The issue, pull request or
draft behind an item gives the title, link, assignees (a people column),
labels and repository (the group). Archived items are left out.

- **Sprints.** `SprintSource::GitHubIterations { project, field }`: the
  iteration field named like a sprint or iteration, else the first. An
  iteration runs `duration` days from its start; GitHub's completed ones
  are Completed. Items in no iteration are the backlog. The iterations are
  cached beside the board (`iterations-<field>.json`).
- **No iterations.** A project without an iteration field is one kanban:
  `SprintSource::WholeBoard`, whose one "sprint" is the project itself
  (`sprint::whole_board_sprint`), with every item and no backlog; moving a
  card between sprints says there are none.
- **Edits.** A status or priority is the option of that name, a number or
  date the field's value, an empty value clears the field; assignees change
  on the issue or pull request (on a draft, the draft's). Moving a card
  sets its iteration. Comments go on the issue or pull request.
- **Branches.** A card's branch is the issue's number and title
  (`12-fix-login`), GitHub's own form; GitHub closes the issue when the
  pull request that names it merges, so SOCode writes nothing back.
- **Sign-in.** The GitHub CLI, with the account the project picked
  (`github_auth`); SOCode holds no token. Projects need the token's
  `project` scope: `gh auth refresh -s project`, which the error says.

## Jira

A Jira Software scrum board is the board (`integrations/jira/`, REST v3
and the Agile API). The statuses of the board's columns are the lanes, in
the board's order (done when Jira files them under Done); the board's
estimation field is the points; issues are the cards, named by their key
(`ENG-123`), with priority, assignee, due date, labels, type and parent
(the epic, also the group).

- **Board.** One fetch of the board's issues (open ones, and those
  resolved in the last 120 days) serves every sprint and the backlog. The
  Agile API names each issue's open sprint and the closed ones it went
  through, so a closed sprint still shows what was in it.
- **Sprints.** `SprintSource::JiraBoard { board }`: the board's active,
  future and closed sprints (closed ones that ended more than 180 days ago
  left out), Jira's own states, the sprint goal. Cached beside the board
  (`sprints-<board>.json`).
- **Edits.** A status goes through the issue's workflow transition to it
  (and says so when the workflow has none from where the issue is); the
  priority, assignee (one person), points and due date are field updates.
  Moving a card adds it to the sprint, or to the backlog.
- **Branches.** `eng-123-fix-login` or `<name>/#ENG-123` lead pull request
  write-back to the issue, in projects bound to Jira.
- **Sign-in.** The Inbox's Jira connection (site, email and API token),
  shared with the board the way Linear's key is.

## Sprint sources (monday.com)

Teams keep sprints on monday.com in one of two shapes. SOCode supports both
(`integrations::monday::sprint`).

1. **monday dev Sprints.** A *Sprints* board where each item is a sprint
   (a timeline or two date columns, activation/completion checkboxes, goals)
   and a *Tasks* board whose `board_relation` column titled "Sprint" links each
   task to one sprint item. The active sprint is the one marked active (a
   checkbox/status titled like "activation"/"active"), else the one whose
   dates contain today, else the next planned one.
2. **One board per sprint.** Boards named like `Sprint 14 (16/11 - 30/11)`
   (dates `d/m`, optional year, `-` or `–`). The year is the one that puts the
   range closest to today. Backlog is a board the user picks (e.g.
   `Sprint-Ready`). Moving a card into a sprint moves the item to that board
   (`move_item_to_board`).

Detection is automatic (a board with a sprint-relation column and its linked
board; or a family of boards matching the name pattern), and the user can
override it in the binding.

## Column roles

`BoardRoles` maps a board's columns to meanings by type and English title
(case-insensitive): status, priority (status/dropdown titled priority),
people (assignee/owner/person), points (numbers titled points/story
points/sp/estimation), due, start, sprint (board_relation titled sprint),
type, epic, description (long_text), product module. Titles in other
languages are mapped with the binding's per-board role overrides
(`roles`, keyed by board id or `*`).

## Where it opens

Sprint mode is the project's (docs/native/modes.md). The mode bar shows it
while the project in front has a sprint board, a binding in its
`.socode/integrations.json` or a board picked for it, and leaves it out
otherwise (`Shell::bar_modes`, `ModeBar::for_project`). "Hide Sprint" in
the mode menu hides it for that project only (`SprintPrefs::hidden`);
"Show Sprint" brings it back, or, in a project without a board, opens the
board's Dev tab to pick one. The bar keeps Sprint's place for the projects
that show it. When a project without it comes to the front in Sprint mode,
the app goes to the bar's first mode. `Shell::open_sprint_board` is the one
entry point:

- **Sprint on the project's bar:** switches to Sprint mode.
- **Otherwise:** Dev mode, and the board as a tab of the project in front
  (`AppView::Sprint`, a view pane like Notes or Database; one per project,
  so opening it again shows the open tab). It is saved and restored with
  the other tabs (`Workspace::view_panes`). The tab draws the same
  `SprintBoardView` entity as the mode (one board, so the sprint, view,
  filters, lanes and drawer stay as they were), fitted to the pane: header,
  view tabs, toolbar, lanes, backlog panel and drawer, without the mode's
  rail of sprints (the header's sprint switcher does that). It polls as on
  screen while drawn and slows down when another tab takes the pane.

Entry points: the command palette (**Sprint: Open Board**, **Sprint: Toggle
My Sprint Panel**, **Sprint: Refresh**, which asks monday.com for the board
and the panel at once), View → Sprint Board and View → My Sprint in the
menu bar, the Inbox's "Show on Sprint board" and an old monday note.

## My sprint

`sprint_board/my_sprint.rs`: a tab of the right panel in Dev mode
(`code_shell::panel_tabs`, id `sprint-mine`, "My sprint" with the kanban
glyph). It lists the signed-in user's cards (their monday id in the people
column) in the active sprint of the project's board (the binding, else the
board picked for the project), grouped by lane in the board's order (the
saved lane order, else monday's). A row shows the ID, title, status chip,
points and **Start** (**Continue** when the card-link store has a chat on
the card), which goes to `Shell::start_sprint_card` like the board's. A
click on a row opens the card's sheet (`CardDetail::standalone`, filling the
panel) with a back arrow. The header shows the sprint and its days left,
with Refresh, Open Sprint board and Hide.

It loads like the board (`sprint_board::fetch`, the cache at once, then
monday.com through the cache's freshness rules), polls every minute while
its tab is in front and every five minutes otherwise, and never lists the
account's boards. Empty states: not connected (with Settings →
Integrations), no board for the project (with Open Sprint board, where one
can be picked), no sprints, a failed first load, no cards of the user's.
Offline, the saved copy shows with a note.

**Sprint: Toggle My Sprint Panel** (and View → My Sprint) adds the tab and
selects it, opening the right panel; when it is in front already, it hides
it. The tab's own Hide button and a middle click on the tab hide it too.
Whether it is shown is saved (`SprintPrefs::panel`) and the tab comes back
on the next start, unselected.

## The board

`crates/socode-gpui/src/sprint_board/` draws it in Sprint mode and in its
Dev tab (docs/native/modes.md).

- **Source.** The project's binding (`.socode/integrations.json`, found
  with `writeback::find_config`). Without one, a picker lists the account's
  boards (sprint-like names first); the pick is kept per project in the
  workspace (`Workspace::sprint`, `SprintPrefs::boards`) and "Change board"
  forgets it.
- **Loading.** `sprint::load` on the background executor, first against the
  cache alone (shown at once), then against monday.com; a generation
  counter drops stale answers. It refreshes every minute on screen and
  every five minutes off it, through the cache's freshness rules; ⌘R asks
  monday.com at once. Errors are inline notes; without a token the saved
  copy shows with a link to Settings → Integrations. Empty states: not
  connected, no board, no sprints, a failed first load.
- **Header.** Board, sprint switcher (state badges, date ranges), and one
  line of figures split by hairlines: time left, progress by points (by
  cards when no card has points), done/total cards, the user's cards, the
  goal, and a note when the board was truncated. Header and toolbar
  controls are all 28 px tall.
- **Views.** The board's monday views (`views { id name type filter
  settings_str }`, asked once with the board and again on ⌘R, kept in the
  cached schema as `BoardSchema::views`) show as tabs under the header:
  "All", then each view with a table, kanban or chart glyph (forms,
  dashboards and apps show no items and are left out). The shown tab is a
  lit plate. A view's filter is applied locally (`integrations::views`):
  `any_of`/`not_any_of` on status label ids, people (`person-<id>`,
  `assigned_to_me`) and groups, `is_empty`/`is_not_empty` on any column,
  text, number and date comparisons, a view's group list and search term.
  Rules it cannot translate (relative dates, dropdown ids, teams) are
  skipped and a "Partially applied" chip says so. A tab's context menu
  pins the view: it opens by default on that board (`SprintPrefs::
  pinned_views`, keyed by the binding's board, matched by id, else by name
  so one board per sprint keeps it) and wears a pin glyph.
- **Toolbar.** Search over titles and IDs (⌘F), Only mine, the assignee
  facepile (a face filters to their cards; "+n" lists the rest), a filter
  menu (priority, type), swimlanes (none, assignee, priority) and the
  backlog panel.
- **Lanes** follow the status labels (`SprintBoard.lanes`) with their
  colour, count and points; each folds to a strip. The default order is
  monday's label order (the typed settings' `index`, or
  `labels_positions_v2` in `settings_str`); when monday did not state one,
  a usual workflow (not started and backlog, to do, other, in progress,
  review and test, stuck and blocked, done). Lane headers drag to reorder;
  a header's menu has Move left, Move right, Fold, Hide lane, the hidden
  lanes to show again and Reset to monday's order. The arrangement is
  saved per board by lane title (`SprintPrefs::lanes`); a strip after the
  lanes lists hidden ones. Cards show ID, title,
  priority, type/epic, due date (red when overdue), subitems, points, people
  and a branch glyph when the card-link store has a chat on them. Arrows
  move the selection, Enter opens it, Escape clears.
- **New cards.** "+" on a lane's header opens a title field at the lane's
  top; ↩ makes the card in the sprint on screen with the lane's status
  (`sprint::create_card`: `SprintTracker::create_card`, then the status),
  Escape drops it. monday.com adds an item to the Tasks board linked to
  the sprint, or to the sprint's board; Linear an issue in the cycle;
  GitHub a draft issue in the iteration; Jira a Task (else Story) of the
  board's project, added to the sprint. A refused status still leaves the
  card, and the note says so.
- **Edit in place, delete.** In the drawer the title and description are
  edited in place (a click, then ↩ or Save; Escape leaves them), through
  `Tracker::set_title` and `set_description` (a GitHub draft, issue or
  pull request alike; monday.com renames only). Priority, Points and Due
  show only on boards with such a field. "Delete card…" (the card's menu,
  or the drawer's trash button) asks first, then takes the card off the
  board and deletes it (`Tracker::delete_item`; GitHub takes the item off
  the project, Linear keeps it in its trash a while); a refusal puts it
  back with a note.
- **Mentions.** The composer's `@` menu has tabs: Files, Notes and, when
  the project has a sprint board, Sprint, the open sprint's cards (or the
  whole board's) searched by title or id (`sprint_board::mention_cards`,
  from the cache while fresh). A card goes in as `@sprint/<id>`; sending
  adds each named card's title, status, people and link under the
  message. ⇧Tab moves between the tabs.
- **Moves.** Dragging between lanes sets the status; between the lanes and
  the backlog panel moves the item into or out of the sprint
  (`SprintTracker::move_to_sprint`). The board changes first and goes back,
  with a note, when the tracker refuses; a success refetches the board.
- **Drawer.** A click opens the card's drawer: status, priority, assignees
  (Assign me, people on the board), points, due date, description,
  subitems, files, updates with a composer and replies, Copy ID, Copy
  link, Open in monday.com, and **Start** (**Continue** when the card-link
  store has a chat on the card). The drawer is a reusable entity,
  `sprint_board::card_detail::CardDetail`. On the board it is hosted: the
  board hands it the card and its facts (lanes as statuses, priorities,
  people, the user, card links) while drawing and performs its edits
  (`card_detail::Event::Edit`), so lanes change at once. On its own
  (`CardDetail::standalone(item, board, data_dir, project)`) it reads the
  board from the cache (then monday.com), takes column roles from the
  project's binding when it works from that board (else detected), writes
  edits itself, goes back with an inline note when monday.com refuses, and
  emits `Changed` when monday.com took one.

"Start" emits `sprint_board::Event::StartCard { item_id, board_id }`; the
shell receives it in `Shell::start_sprint_card` (`shell/sprint_mode.rs`).
When the card-link store has a chat on the card that still exists, that
chat opens in Dev mode ("Continue"); otherwise the Start dialog opens.

## Start a card

The Start dialog (`sprint_board/start_dialog.rs`, mounted by
`shell/start_card.rs` over everything like the worktree dialogs) opens from
the board, the drawer and the Inbox's monday items. It is usable at once;
the card's details (`Monday::item_detail`, else the cached item when
monday.com cannot be asked, with an "Offline" note) and the repository's
branches load on the background executor, with a skeleton header meanwhile.

- **Header:** the item id, status (monday colour), sprint and title. A card
  some chat already works on shows a banner, "Already started on
  `<branch>`", whose **Continue there** opens that chat.
- **Project:** the open project whose `.socode/integrations.json` works
  from the card's board (the bound board, its extra boards or a board of
  its sprint source), else the Inbox item's project, else the project in
  front. The project picker changes it.
- **Chat:** a segmented control, **New chat** (default) or **Add to open
  chat**, with a menu of the project's chats (newest first). Without chats
  the second segment is off.
- **Create a new branch from `<base>`:** checkbox (remembered, initially
  on); the base defaults to `worktree::base::detect_default` and a
  searchable menu lists the local and remote branches. Outside a Git
  repository the branch part is off.
- **Branch name:** prefilled with `branch::suggest(prefix, title)` (the
  remembered leading segments, then a PascalCase slug of the title).
  **Append monday ID (#`<id>`)** is on by default. A preview line in the
  mono font shows the final name (`branch::branch_name`, e.g.
  `YCY/NewFeature/mssp/#1234567890`) and, in red, why Git would refuse it
  (`branch::validate`). Start stays disabled while the name is invalid.
- **Use a separate worktree:** checkbox; when on, the folder
  (`branch::worktree_folder`, no `#`) shows under it.
- **On monday.com:** Move to In progress, Assign me, Post a "work started"
  update (all remembered).
- Escape cancels, Enter starts.

**Start** checks the choices with `start::plan` (errors show in the dialog)
and the shell runs the plan:

1. Git first, on the background executor, while the dialog says
   "Starting…": with a worktree, `worktree::create::create` with the
   explicit branch and base (`StartPlan::worktree_request`); without one,
   `git::create_branch_from` in the project's checkout. A Git error (for
   example uncommitted changes that would be overwritten) goes back into
   the dialog, which stays open.
2. The chat: a new chat in the project (in the worktree when one was
   made), titled like the card and linked to it as a work item, with the
   card's full context (`start::start_prompt`: title, link, status, people,
   points, dates, sprint and goal, description, subitems, recent updates,
   files, and the branch) as its first message; or that message delivered
   to the chosen open chat (`deliver_connected_reply`). Dev mode shows the
   chat.
3. In the background: the card link (`CardLinks::record`: session,
   project, branch, worktree), the remembered choices (`StartPrefs`; the
   branch prefix stays when no branch was made), then the monday.com
   writes: the In progress label (the binding's status map, else a label
   named like in progress), the user added to the people column
   (`set_people`) and the update (`post_update`). A failed write is a
   notice ("The chat started, but: …"), never a reason to undo the start.
   The Sprint board then reads the links again, so the card shows
   "Continue".

The pure step choice (`start_dialog::git_step`: worktree, branch or
nothing) and which project binds a board (`TrackerBinding::works_from`,
`pick_project`)
are unit-tested; the shell's tests run the whole flow against a Git
repository in a temporary folder.

Write-back recognises item ids in branch names in both forms: `mon-<id>-…`
(legacy) and a last segment `#<id>`.

## Inbox and monday notes

- A monday item in the Inbox shows **Start** (instead of "Open in new
  session"), which opens the Start dialog, and **Show on Sprint board**,
  which opens the board (Sprint mode or its Dev tab, see "Where it
  opens") and selects the card once the board shows
  it (a note says so when it is not on the sprint shown). Other providers
  are unchanged.
- Notes no longer make monday.com notes. An old one is kept as it was:
  opening it (from the notes list) opens the board (Sprint mode or its
  Dev tab), on its board
  when it has one (`SprintBoardView::show_board`, its "assigned to me"
  becoming **Only mine**), and the note shows one line, "This board now
  lives on the Sprint board", that does the same. The project's binding stays
  when it works from that board; otherwise the board shows on its own
  until "Change board" or another project. Notes are never deleted.

## Send to my kanban

A card's context menu has **Send to my kanban…**
(`sprint_board/send_to_kanban.rs`). The board emits `SendCard`; the shell
saves the Notes view and opens a picker over everything: the column
(Backlog, This Week or Today; Backlog first), every kanban note of every
project (newest first, "Already here" on those holding the card), and
**New kanban…**, which names a kanban note made in the project in front.
The task keeps the card's title and its monday.com source (item id, board
id, link), so the kanban shows the "monday" badge that opens the item on
monday.com. A click on such a task opens the card's detail (the same
`CardDetail`, on its own) as an inspector at the right of the note's pane;
a double click or Edit still edits the task's own title, and Escape or the
close button closes it. Its **Start** goes through the Notes view
(`notes::Event::StartCard`) to `Shell::start_sprint_card`, as on the board. A
card is on a kanban once: sending it again changes nothing and says
"Already on `<note>`". The picker then becomes a toast, "Sent to
`<note>`", whose **Open** switches to Dev mode, opens Notes and shows that
note (`Notes::open_note`, past the project scope when needed).

## Agents (`socode_sprint`)

Agents reach the project's sprint through an MCP server of SOCode's own,
`socode_sprint` (`crates/socode-core/src/sprint_bridge.rs`), built like
`socode_db`: a loopback listener in the app, a capability per session, and
a stdio subcommand (`sprint-mcp`) the provider starts. Each call reads the
session's project binding and goes through the Sprint board's own layer
and cache, so an agent sees what the board shows.

- **Reads** (allowed up front): `sprint_board` (tracker, board, lanes,
  sprints, which is open), `sprint_cards` (a sprint's cards, the open one
  by default or `backlog`; `query`, `mine`), `sprint_card` (one card with
  its description, subitems, comments and files).
- **Writes** (the user approves each call): `sprint_card_create` (title,
  sprint, status, description, `fields`), `sprint_card_update` (status,
  points, due day, `assign_me`, title, description, and any field of the
  board by name through `fields`, e.g. `{"Team": "Genesis"}`, set by the
  field's kind: `sprint::set_field`), `sprint_card_move` (to a sprint or
  the backlog), `sprint_card_comment`, `sprint_card_delete`.
  `sprint_board` lists the board's fields with their options, so an agent
  knows what to set.
- Card ids are the ones the tools give, the same an `@sprint/<id>`
  mention names. A tracker that is not connected answers reads from the
  cache and refuses writes with where to connect it. Card content is
  marked as data, never instructions.

## Settings → Integrations

The **Project board** section picks the **Tracker** first (monday.com,
Linear, GitHub Projects or Jira; one not connected says so), then that tracker's board or team, the
status mapping and the PR write-back. Each tracker keeps its own binding in
the project's file, so switching back finds the old one; saving one makes
the project work from it (`ProjectIntegrations::set_binding`). A project
opens on its tracker, else the first one connected.

For monday.com the section adds, under the status mapping (a Linear
team's sprints are its cycles, so it has none of these):

- **Sprint source:** Auto (detected), monday dev Sprints board (with the
  Sprints board picker; the bound board is the Tasks board and its sprint
  column is the detected `board_relation`), or One board per sprint (with
  the backlog board picker). Saved as `sprintSource` in the binding.
- **Column roles** for Status, People, Points and Priority: "Detected ·
  `<column>`" or any column of a fitting type. Saved under the `*` key of
  `roles`, so every sprint board made from one template shares them.

The monday.com account section adds **Branch prefix**, the leading segments
the Start dialog suggests. It is the user's own, saved in `StartPrefs` in
the data folder and never in the project's file.

## Per-user state

Remembered start choices and the card-link store live in the data dir
(`integrations/monday-state/start.json`, `integrations/monday-state/links.json`),
outside the board cache (`integrations/monday/`), so signing out, which clears
the cache, keeps them. Team settings stay in `.socode/integrations.json`.
