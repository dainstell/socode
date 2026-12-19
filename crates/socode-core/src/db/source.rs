//! Saved data sources (`datasources.json`, no secrets) and their passwords
//! (OS credential store).

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DbColor {
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Purple,
    Gray,
}

/// The kind of server a data source talks to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DbKind {
    /// Files written before MongoDB support had no kind: they are PostgreSQL.
    #[default]
    Postgres,
    #[serde(rename = "mongodb")]
    MongoDb,
    Redis,
}

impl DbKind {
    pub const ALL: [Self; 3] = [Self::Postgres, Self::MongoDb, Self::Redis];

    pub fn label(self) -> &'static str {
        match self {
            Self::Postgres => "PostgreSQL",
            Self::MongoDb => "MongoDB",
            Self::Redis => "Redis",
        }
    }

    pub fn default_port(self) -> u16 {
        match self {
            Self::Postgres => 5432,
            Self::MongoDb => 27017,
            Self::Redis => 6379,
        }
    }

    /// The extension a console of this kind is saved with.
    pub fn console_extension(self) -> &'static str {
        match self {
            Self::Postgres => "sql",
            Self::MongoDb => "js",
            Self::Redis => "redis",
        }
    }

    /// How a line comment starts in its console language.
    pub fn line_comment(self) -> &'static str {
        match self {
            Self::Postgres => "--",
            Self::MongoDb => "//",
            Self::Redis => "#",
        }
    }
}

/// What agents in SOCode sessions may do with a data source through the
/// built-in `socode_db` MCP server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum McpAccess {
    /// Agents do not see the source at all.
    Off,
    /// Agents read: every statement runs in a read-only session.
    #[default]
    Read,
    /// Agents may also write, through a separate tool the provider asks about.
    Write,
}

impl McpAccess {
    pub const ALL: [Self; 3] = [Self::Off, Self::Read, Self::Write];

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Read => "Read",
            Self::Write => "Read & write",
        }
    }

    /// The footer's short badge.
    pub fn badge(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Read => "ro",
            Self::Write => "rw",
        }
    }
}

/// The agent access a picker offers: [`McpAccess`] with writes split into
/// asked and unasked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AgentAccess {
    Off,
    Read,
    /// Writes, each approved by the user in SOCode.
    Write,
    /// Writes without asking: only when the user picks it.
    WriteUnasked,
}

impl AgentAccess {
    pub const ALL: [Self; 4] = [Self::Off, Self::Read, Self::Write, Self::WriteUnasked];

    pub fn of(source: &DataSource) -> Self {
        match source.mcp {
            McpAccess::Off => Self::Off,
            McpAccess::Read => Self::Read,
            McpAccess::Write if source.mcp_write_unasked => Self::WriteUnasked,
            McpAccess::Write => Self::Write,
        }
    }

    pub fn apply(self, source: &mut DataSource) {
        source.mcp = match self {
            Self::Off => McpAccess::Off,
            Self::Read => McpAccess::Read,
            Self::Write | Self::WriteUnasked => McpAccess::Write,
        };
        source.mcp_write_unasked = self == Self::WriteUnasked;
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Read => "Read",
            Self::Write => "Read & write, ask first",
            Self::WriteUnasked => "Read & write, never ask",
        }
    }

    /// A stable key for action ids.
    pub fn key(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Read => "read",
            Self::Write => "write",
            Self::WriteUnasked => "write-unasked",
        }
    }

    /// The footer's short badge.
    pub fn badge(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Read => "ro",
            Self::Write => "rw",
            Self::WriteUnasked => "rw!",
        }
    }
}

/// The program that makes a remote server reachable on the source's local
/// port (`127.0.0.1:<DataSource::port>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum TunnelKind {
    /// `alloydb-auth-proxy <instance> --port=<port> [--public-ip]`
    #[default]
    #[serde(rename = "alloydb")]
    AlloyDb,
    /// `cloud-sql-proxy <instance> --port=<port>`
    #[serde(rename = "cloudsql")]
    CloudSql,
    /// `kubectl port-forward <target> <port>:<remote_port>`
    #[serde(rename = "kubectl")]
    Kubectl,
    /// Any command, run with `sh -c` (an `ssh -N -L …`, say).
    #[serde(rename = "custom")]
    Custom,
}

impl TunnelKind {
    pub const ALL: [Self; 4] = [Self::AlloyDb, Self::CloudSql, Self::Kubectl, Self::Custom];

    pub fn label(self) -> &'static str {
        match self {
            Self::AlloyDb => "AlloyDB proxy",
            Self::CloudSql => "Cloud SQL proxy",
            Self::Kubectl => "kubectl port-forward",
            Self::Custom => "Custom command",
        }
    }
}

/// How a data source's local port is opened. The port itself is the
/// source's `port`; the host is the loopback.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Tunnel {
    pub kind: TunnelKind,
    /// AlloyDB: `projects/…/instances/…`; Cloud SQL: `project:region:instance`;
    /// kubectl: `svc/name`, `pod/name` or `deploy/name`.
    pub instance: String,
    /// AlloyDB: `--public-ip`.
    pub public_ip: bool,
    /// kubectl: the port on the target.
    pub remote_port: Option<u16>,
    /// kubectl: `-n`.
    pub namespace: String,
    /// kubectl: `--context`.
    pub context: String,
    /// Extra arguments for the proxy or kubectl.
    pub args: Vec<String>,
    /// Custom: the whole command, run by `sh -c`.
    pub command: String,
}

/// Redis: a named group of keys, by pattern and optionally type, for
/// browsing them together and acting on all of them at once.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyGroup {
    pub name: String,
    /// A `MATCH` pattern: `session:*`, `flask_cache_*`.
    pub pattern: String,
    /// `string`, `hash`, … ; empty for every type.
    pub kind: String,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DataSource {
    pub id: String,
    pub name: String,
    pub kind: DbKind,
    pub host: String,
    pub port: u16,
    pub database: String,
    pub user: String,
    /// Keep the password in the OS credential store.
    pub save_password: bool,
    /// The session refuses writes (`default_transaction_read_only=on`).
    pub read_only: bool,
    pub color: Option<DbColor>,
    pub comment: String,
    pub application_name: String,
    pub statement_timeout_ms: Option<u32>,
    pub search_path: Option<String>,
    /// The projects this source belongs to; empty means every project.
    pub projects: Vec<String>,
    /// MongoDB: a full connection string (`mongodb://…`, `mongodb+srv://…`).
    /// When set it replaces host and port; user and password still apply.
    pub uri: String,
    /// MongoDB: the database the user authenticates against (`authSource`).
    pub auth_source: String,
    /// MongoDB: connect over TLS.
    pub tls: bool,
    /// Opened before connecting when the port is not listening yet.
    pub tunnel: Option<Tunnel>,
    /// What agents may do with this source.
    pub mcp: McpAccess,
    /// With [`McpAccess::Write`], agents' writes run without the user
    /// approving each one in SOCode. Off unless the user picks it, whatever
    /// the session's own permission mode.
    pub mcp_write_unasked: bool,
    /// Redis: what splits key names into folders in the tree; empty is `:`.
    pub key_separator: String,
    /// A production server: destructive actions ask for its name to be typed.
    pub production: bool,
    /// Redis: the key groups saved for this source.
    pub key_groups: Vec<KeyGroup>,
}

impl DataSource {
    /// Whether the source is offered in `place`: a project, or a folder
    /// inside one. Sources with no projects are offered everywhere.
    pub fn in_project(&self, place: &str) -> bool {
        let place = crate::files::path_key(place);
        self.projects.is_empty()
            || self.projects.iter().any(|project| {
                let project = crate::files::path_key(project);
                place == project
                    || place
                        .strip_prefix(project.trim_end_matches('/'))
                        .is_some_and(|rest| rest.starts_with('/'))
            })
    }
}

impl Default for DataSource {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            kind: DbKind::Postgres,
            host: "127.0.0.1".into(),
            port: 5432,
            database: String::new(),
            user: String::new(),
            save_password: false,
            read_only: true,
            color: None,
            comment: String::new(),
            application_name: "SOCode".into(),
            statement_timeout_ms: None,
            search_path: None,
            projects: Vec::new(),
            uri: String::new(),
            auth_source: String::new(),
            tls: false,
            tunnel: None,
            mcp: McpAccess::Read,
            mcp_write_unasked: false,
            key_separator: String::new(),
            production: false,
            key_groups: Vec::new(),
        }
    }
}

impl std::fmt::Debug for DataSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DataSource")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("kind", &self.kind)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("database", &self.database)
            .field("user", &self.user)
            .field("read_only", &self.read_only)
            .finish_non_exhaustive()
    }
}

impl DataSource {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.into(),
            ..Self::default()
        }
    }

    /// A new source of `kind`, with that kind's port.
    pub fn new_of(kind: DbKind, name: impl Into<String>) -> Self {
        Self {
            kind,
            port: kind.default_port(),
            ..Self::new(name)
        }
    }

    pub fn is_mongo(&self) -> bool {
        self.kind == DbKind::MongoDb
    }

    pub fn is_redis(&self) -> bool {
        self.kind == DbKind::Redis
    }

    /// The same server, user and settings, whatever groups it keeps:
    /// editing groups needs no new connection.
    pub fn same_connection(&self, other: &DataSource) -> bool {
        let strip = |s: &DataSource| DataSource {
            key_groups: Vec::new(),
            ..s.clone()
        };
        strip(self) == strip(other)
    }
}

/// The saved list, one JSON file in `dir`.
pub struct DataSourceStore {
    path: PathBuf,
}

/// The credential store service of data source passwords (`com.monocode.db`
/// before 2026-12-06; [`crate::app_dirs`] moves the old items).
pub const KEYRING_SERVICE: &str = "dev.socode.desktop.db";

impl DataSourceStore {
    pub fn new(dir: &Path) -> Self {
        Self {
            path: dir.join("datasources.json"),
        }
    }

    pub fn load(&self) -> Vec<DataSource> {
        std::fs::read(&self.path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, sources: &[DataSource]) -> Result<(), String> {
        let json = serde_json::to_vec_pretty(sources).map_err(|e| e.to_string())?;
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, json).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &self.path).map_err(|e| e.to_string())
    }
}

/// Where secrets live. The OS credential store in the app; a map in tests.
trait Backend {
    /// `Ok(None)` is "nothing stored"; `Err` is "could not look": the store
    /// was locked, or access was refused. The two must never be confused.
    fn get(&self, account: &str) -> Result<Option<String>, String>;
    fn set(&self, account: &str, value: &str) -> Result<(), String>;
}

struct Keyring;

impl Backend for Keyring {
    fn get(&self, account: &str) -> Result<Option<String>, String> {
        let entry =
            crate::credentials::entry(KEYRING_SERVICE, account).map_err(|e| e.to_string())?;
        match entry.get_password() {
            Ok(password) => Ok(Some(password)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(error.to_string()),
        }
    }

    fn set(&self, account: &str, value: &str) -> Result<(), String> {
        crate::credentials::entry(KEYRING_SERVICE, account)
            .map_err(|e| e.to_string())?
            .set_password(value)
            .map_err(|e| e.to_string())
    }
}

/// The account holding every password as one JSON map.
pub const VAULT_ACCOUNT: &str = "passwords";

/// Data source passwords, kept as one credential store item and read at
/// most once per run. macOS asks for permission once per item it did not
/// create (and again for each rebuilt, differently signed app); one item
/// and one read means one question, not one per data source per connect.
/// Older versions kept an item per data source: those are read when a
/// source is first used, and move into the single item.
///
/// A read that fails (access refused, the keychain locked) is not remembered:
/// the next lookup asks again, and nothing is ever written back from a map
/// that was never read, which would replace every saved password with one.
struct Vault<B: Backend> {
    backend: B,
    map: Option<std::collections::BTreeMap<String, String>>,
}

impl<B: Backend> Vault<B> {
    fn new(backend: B) -> Self {
        Self { backend, map: None }
    }

    fn map(&mut self) -> Result<&mut std::collections::BTreeMap<String, String>, String> {
        if self.map.is_none() {
            let loaded = match self.backend.get(VAULT_ACCOUNT)? {
                Some(json) => serde_json::from_str(&json)
                    .map_err(|_| "The saved passwords could not be read.".to_owned())?,
                None => Default::default(),
            };
            self.map = Some(loaded);
        }
        Ok(self.map.get_or_insert_with(Default::default))
    }

    fn persist(&mut self) -> Result<(), String> {
        let json = serde_json::to_string(self.map()?).map_err(|e| e.to_string())?;
        self.backend.set(VAULT_ACCOUNT, &json)
    }

    fn get(&mut self, id: &str) -> Result<Option<String>, String> {
        if let Some(found) = self.map()?.get(id) {
            return Ok(Some(found.clone()));
        }
        // A password saved by an older version, in its own item.
        let Ok(Some(legacy)) = self.backend.get(id) else {
            return Ok(None);
        };
        self.map()?.insert(id.to_owned(), legacy.clone());
        let _ = self.persist();
        Ok(Some(legacy))
    }

    fn save(&mut self, id: &str, password: &str) -> Result<(), String> {
        self.map()?.insert(id.to_owned(), password.to_owned());
        self.persist()
    }

    fn forget(&mut self, id: &str) {
        if self.map().is_ok_and(|map| map.remove(id).is_some()) {
            let _ = self.persist();
        }
    }
}

fn vault() -> &'static std::sync::Mutex<Vault<Keyring>> {
    static VAULT: std::sync::OnceLock<std::sync::Mutex<Vault<Keyring>>> =
        std::sync::OnceLock::new();
    VAULT.get_or_init(|| std::sync::Mutex::new(Vault::new(Keyring)))
}

/// The saved password, `None` when none is saved. An `Err` means the store
/// could not be read (locked, or access refused), not that there is no password.
pub fn saved_password_checked(id: &str) -> Result<Option<String>, String> {
    vault()
        .lock()
        .map_err(|_| "The credential store is busy.".to_owned())?
        .get(id)
}

pub fn saved_password(id: &str) -> Option<String> {
    saved_password_checked(id).ok().flatten()
}

pub fn save_password(id: &str, password: &str) -> Result<(), String> {
    vault()
        .lock()
        .map_err(|_| "The credential store is busy.".to_owned())?
        .save(id, password)
}

pub fn forget_password(id: &str) {
    if let Ok(mut vault) = vault().lock() {
        vault.forget(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_source_belongs_to_its_projects_and_their_folders_or_to_all() {
        let mut source = DataSource::new("db");
        assert!(source.in_project("/work/a"));
        source.projects = vec!["/work/a".into()];
        assert!(source.in_project("/work/a"));
        assert!(source.in_project("/work/a/"));
        assert!(source.in_project("/work/a/src"));
        assert!(!source.in_project("/work/ab"));
        assert!(!source.in_project("/work/b"));
        // Files written before projects existed load with none: everywhere.
        let old: DataSource = serde_json::from_str(r#"{"id":"x","name":"x"}"#).unwrap();
        assert!(old.projects.is_empty() && old.in_project("/anywhere"));
    }

    #[test]
    fn sources_round_trip_without_a_password_field() {
        let dir = tempfile::tempdir().unwrap();
        let store = DataSourceStore::new(dir.path());
        assert!(store.load().is_empty());
        let mut a = DataSource::new("app@prod");
        a.port = 5400;
        a.color = Some(DbColor::Red);
        store.save(std::slice::from_ref(&a)).unwrap();
        assert_eq!(store.load(), vec![a]);
        let text = std::fs::read_to_string(dir.path().join("datasources.json")).unwrap();
        assert!(!text.to_lowercase().contains("\"password\""));
    }

    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::rc::Rc;

    /// A credential store in memory that counts how often it is read.
    #[derive(Clone, Default)]
    struct Fake {
        items: Rc<RefCell<HashMap<String, String>>>,
        reads: Rc<RefCell<usize>>,
        /// Reads fail while this is set, like a refused or locked keychain.
        locked: Rc<RefCell<bool>>,
    }

    impl Backend for Fake {
        fn get(&self, account: &str) -> Result<Option<String>, String> {
            *self.reads.borrow_mut() += 1;
            if *self.locked.borrow() {
                return Err("User interaction is not allowed.".into());
            }
            Ok(self.items.borrow().get(account).cloned())
        }
        fn set(&self, account: &str, value: &str) -> Result<(), String> {
            self.items.borrow_mut().insert(account.into(), value.into());
            Ok(())
        }
    }

    #[test]
    fn passwords_share_one_item_and_it_is_read_once() {
        let fake = Fake::default();
        let mut vault = Vault::new(fake.clone());
        vault.save("a", "pw-a").unwrap();
        vault.save("b", "pw-b").unwrap();
        *fake.reads.borrow_mut() = 0;
        // A new run: nothing cached yet.
        let mut vault = Vault::new(fake.clone());
        for _ in 0..5 {
            assert_eq!(vault.get("a").unwrap().as_deref(), Some("pw-a"));
            assert_eq!(vault.get("b").unwrap().as_deref(), Some("pw-b"));
        }
        assert_eq!(
            *fake.reads.borrow(),
            1,
            "ten lookups, one read of the store"
        );
        assert_eq!(
            fake.items.borrow().len(),
            1,
            "every password is in the one item"
        );
    }

    #[test]
    fn a_password_forgotten_is_gone_for_good() {
        let fake = Fake::default();
        let mut vault = Vault::new(fake.clone());
        vault.save("a", "pw").unwrap();
        vault.forget("a");
        assert_eq!(Vault::new(fake).get("a"), Ok(None));
    }

    #[test]
    fn a_password_from_an_older_version_moves_into_the_single_item() {
        let fake = Fake::default();
        fake.items
            .borrow_mut()
            .insert("old-id".into(), "legacy-pw".into());
        let mut vault = Vault::new(fake.clone());
        assert_eq!(vault.get("old-id").unwrap().as_deref(), Some("legacy-pw"));
        *fake.reads.borrow_mut() = 0;
        let mut vault = Vault::new(fake.clone());
        assert_eq!(vault.get("old-id").unwrap().as_deref(), Some("legacy-pw"));
        assert_eq!(
            *fake.reads.borrow(),
            1,
            "next run it comes from the single item"
        );
        assert_eq!(vault.get("never-saved"), Ok(None));
    }

    #[test]
    fn a_refused_read_is_an_error_not_a_missing_password_and_is_asked_again() {
        let fake = Fake::default();
        Vault::new(fake.clone()).save("a", "pw-a").unwrap();
        *fake.locked.borrow_mut() = true;
        let mut vault = Vault::new(fake.clone());
        assert!(vault.get("a").is_err(), "locked is not 'no password'");
        assert!(vault.get("a").is_err(), "and the failure is not remembered");
        *fake.locked.borrow_mut() = false;
        assert_eq!(
            vault.get("a").unwrap().as_deref(),
            Some("pw-a"),
            "once the keychain answers, the password is there"
        );
    }

    #[test]
    fn nothing_is_written_back_from_a_map_that_was_never_read() {
        let fake = Fake::default();
        Vault::new(fake.clone()).save("a", "pw-a").unwrap();
        *fake.locked.borrow_mut() = true;
        let mut vault = Vault::new(fake.clone());
        assert!(vault.save("b", "pw-b").is_err());
        vault.forget("a");
        *fake.locked.borrow_mut() = false;
        let mut fresh = Vault::new(fake);
        assert_eq!(
            fresh.get("a").unwrap().as_deref(),
            Some("pw-a"),
            "the other password survived the failed save and forget"
        );
        assert_eq!(fresh.get("b").unwrap(), None);
    }

    #[test]
    fn an_unreadable_vault_is_never_replaced() {
        let fake = Fake::default();
        fake.items
            .borrow_mut()
            .insert(VAULT_ACCOUNT.into(), "{ not json".into());
        let mut vault = Vault::new(fake.clone());
        assert!(vault.get("a").is_err());
        assert!(vault.save("a", "pw").is_err());
        assert_eq!(
            fake.items.borrow()[VAULT_ACCOUNT],
            "{ not json",
            "left exactly as it was"
        );
    }

    #[test]
    fn new_sources_are_read_only_and_older_files_fill_defaults() {
        assert!(DataSource::new("x").read_only);
        let parsed: Vec<DataSource> =
            serde_json::from_str(r#"[{"id":"1","name":"n","host":"h"}]"#).unwrap();
        assert!(parsed[0].read_only);
        assert_eq!(parsed[0].port, 5432);
        assert_eq!(
            parsed[0].kind,
            DbKind::Postgres,
            "older files are PostgreSQL"
        );
    }

    #[test]
    fn a_mongodb_source_round_trips_with_its_own_fields() {
        let dir = tempfile::tempdir().unwrap();
        let store = DataSourceStore::new(dir.path());
        let mut source = DataSource::new_of(DbKind::MongoDb, "atlas");
        assert_eq!(source.port, 27017);
        source.uri = "mongodb+srv://cluster0.example.net/app".into();
        source.auth_source = "admin".into();
        source.tls = true;
        store.save(std::slice::from_ref(&source)).unwrap();
        let text = std::fs::read_to_string(dir.path().join("datasources.json")).unwrap();
        assert!(text.contains("\"kind\": \"mongodb\""), "{text}");
        assert_eq!(store.load(), vec![source]);
    }
}
