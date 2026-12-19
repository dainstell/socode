# Database

The **Database** view (left menu) is a PostgreSQL and MongoDB client modelled
on IntelliJ's Database tool: the data source tree on the left, SQL consoles at
the top right and the result grid at the bottom right.

## Data sources

- Add, edit, remove and **Test Connection** a data source from the tree. A new
  source is **read-only** by default (`default_transaction_read_only=on` for
  PostgreSQL; MongoDB rejects write methods); turning that off is a deliberate
  choice in the dialog.
- Fields: name, host, port, database, user, password (optionally saved in the
  keychain), read-only, color (for example red for production), comment, and
  under Advanced `application_name`, `statement_timeout` and `search_path`.
- The tree lists data source → schema → tables / views / materialized views →
  columns, loaded when a node is expanded, with Refresh in each node's context
  menu. Introspection uses its own connection, so it never touches a console's
  transaction.

## Consoles and results

- Each data source has any number of consoles, each with its own connection:
  a long query does not block another console, and `SET`, temporary tables and
  transactions stay inside their console. Console texts are saved on disk.
- `Cmd+Enter` runs the selection or the statement under the cursor,
  `Cmd+Shift+Enter` the whole script in order (it stops at the first error),
  `Esc` cancels the running query.
- The grid shows up to the chosen row limit (100, 500, 1000 or 5000; 500 by
  default) and says when there is more. `NULL` is shown dimmed, numbers are
  right-aligned, double-click or `Space` previews a cell (JSON pretty-printed).
  Drag a column header's right edge to size the column; double-click the edge
  to fit it. `Cmd+C` copies a cell, `Shift+Cmd+C` a row.
- The status line shows the time to the first response and in total, the row
  count and affected rows. An error shows its message, detail and hint, and
  marks its position in the editor.

| Shortcut | Action |
|---|---|
| `Cmd+Enter` | run the statement / selection |
| `Cmd+Shift+Enter` | run the whole script |
| `Esc` | cancel the running query |
| `Cmd+T` | new console |
| `Cmd+W` | close the console |
| `Cmd+C` / `Shift+Cmd+C` | copy cell / row |
| `Cmd+R` | refresh the selected tree node |

## Tunnels

A data source can carry a tunnel: `alloydb` (AlloyDB Auth Proxy), `cloudsql`
(Cloud SQL Auth Proxy), `kubectl` (port-forward) or `custom` (a shell
command). The local port is the source's port on loopback; sources on the same
port share one tunnel. Connecting opens the tunnel first when the port is not
listening, for the console, the tree, Test Connection and agents alike. The
proxy runs in its own session and keeps running after SOCode quits; its status
(running, opening, failed with the log's last line, port taken by something
else) comes from `lsof`.

## Footer

**Databases**, left of the branch button, lists the project's sources with a
status dot (green connected, blue tunnel open, yellow opening, red error,
orange port taken). Its menu connects and disconnects, opens and stops tunnels,
shows the tunnel log, sets agent access (Off, Read, Read & write with each
write asked, Read & write never asking) and offers
**Find existing connections…**, which reads:

- aliases and functions in `~/.zshrc` and the other shell start-up files that
  run `cloud-sql-proxy`, `alloydb-auth-proxy` or `kubectl port-forward`
  (`source` is followed one level deep; lines holding a password or token are
  skipped);
- proxies and port-forwards running right now.

Connections that are already data sources are left out; the rest are added
in one go, with their passwords in the keychain.

## Agents (`socode_db`)

Every agent session gets the built-in `socode_db` MCP server, which sees only
the project's sources whose agent access is not Off. Its tools are
`db_list_sources`, `db_list_databases`, `db_list_schemas`, `db_list_tables`,
`db_describe_table`, `db_search`, `db_query`, `db_explain` and `db_execute`.
Reads always run read-only, one statement at a time, limited in rows, time and
size. `db_execute` works only on **Read & write** sources.

SOCode asks the user itself, in a dialog over the window, whatever the
session's permission mode (Full access included):

- before an agent's call connects to a source nothing is connected to yet
  (opening its tunnel if it is stopped). Once allowed, or once the user
  connects in the Database view, agents use it until it is disconnected or
  edited, or SOCode quits;
- before every `db_execute`, showing the statement formatted. Only the
  **Read & write, never ask** access runs writes without asking; it is
  picked in the footer's menu, the data source dialog or onboarding, never by
  default.

A question unanswered for five minutes refuses the call, and Escape refuses
it; nothing allows it from the keyboard. Every agent statement lands with its result in the source's
**Agent** console, and an audit log is kept in `<data>/db/mcp-audit.jsonl`.

## Storage

Files live in `db/` in the app's data directory
(`~/Library/Application Support/SOCode/db/` for release builds, `SOCode
Development` or `SOCODE_NATIVE_DATA_DIR` for development builds):

| File | Contents |
|---|---|
| `datasources.json` | the data sources, without passwords |
| `consoles/<source-id>/<n>.sql` | console texts (0600) |
| `state.json` | open consoles, widths and dividers, the selected node, the row limit |
| `tunnels/{logs,pids,locks}` | tunnel logs, process ids and per-port locks |

Saved passwords are kept in the keychain under the service
`dev.socode.desktop.db`, as one item (account `passwords`) holding a JSON map
keyed by source id. A password that is not saved is kept in memory and asked
for again after a restart. Passwords are never logged.
