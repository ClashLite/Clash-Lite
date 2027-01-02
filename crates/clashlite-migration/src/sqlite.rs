//! Read-only SQLite reader backed by system `libsqlite3` (`rusqlite`) on macOS
//! and Linux for newer FlClash `database.sqlite` backups.
//!
//! Windows and Android do not link system `libsqlite3` and return
//! `flclash_unsupported` when a `database.sqlite` source is encountered.

#[derive(Debug, Clone, PartialEq)]
pub enum SqlValue {
    Null,
    Int(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

impl SqlValue {
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            SqlValue::Int(n) => Some(*n),
            SqlValue::Real(f) if f.is_finite() => Some(*f as i64),
            SqlValue::Text(s) => s.trim().parse::<i64>().ok(),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            SqlValue::Text(s) => Some(s.as_str()),
            _ => None,
        }
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
mod imp {
    use super::SqlValue;
    use rusqlite::{Connection, OpenFlags, types::ValueRef};
    use std::collections::BTreeMap;
    use std::io::Write;

    const SQLITE_MAGIC: &[u8; 16] = b"SQLite format 3\0";

    pub struct SqliteDb {
        conn: Connection,
        _file: tempfile::NamedTempFile,
    }

    impl SqliteDb {
        pub fn open(bytes: &[u8]) -> Result<Self, String> {
            if bytes.len() < 100 || &bytes[..16] != SQLITE_MAGIC {
                return Err("flclash_db_invalid".into());
            }
            let mut file = tempfile::NamedTempFile::new().map_err(|_| "flclash_db_invalid")?;
            file.write_all(bytes).map_err(|_| "flclash_db_invalid")?;
            file.flush().map_err(|_| "flclash_db_invalid")?;
            let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
            let conn = Connection::open_with_flags(file.path(), flags)
                .map_err(|_| "flclash_db_invalid")?;
            // Force header & schema validation upfront so corrupted databases fail on open.
            conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| {
                r.get::<_, i64>(0)
            })
            .map_err(|_| "flclash_db_invalid")?;
            Ok(Self { conn, _file: file })
        }

        pub fn has_table(&self, name: &str) -> bool {
            self.conn
                .query_row(
                    "SELECT 1 FROM sqlite_master WHERE type = 'table' AND lower(name) = lower(?1) LIMIT 1",
                    [name],
                    |_| Ok(()),
                )
                .is_ok()
        }

        pub fn read_table(&self, name: &str) -> Result<Vec<BTreeMap<String, SqlValue>>, String> {
            if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') || name.is_empty() {
                return Err("flclash_db_invalid".into());
            }
            let sql = format!("SELECT * FROM \"{name}\"");
            let mut stmt = self
                .conn
                .prepare(&sql)
                .map_err(|_| "flclash_db_invalid".to_string())?;
            let cols: Vec<String> = stmt.column_names().map(str::to_owned).collect();
            let mut rows = stmt
                .query([])
                .map_err(|_| "flclash_db_invalid".to_string())?;
            let mut out = Vec::new();
            while let Some(row) = rows.next().map_err(|_| "flclash_db_invalid".to_string())? {
                let mut map = BTreeMap::new();
                for (idx, col) in cols.iter().enumerate() {
                    let val = match row
                        .get_ref(idx)
                        .map_err(|_| "flclash_db_invalid".to_string())?
                    {
                        ValueRef::Null => SqlValue::Null,
                        ValueRef::Integer(n) => SqlValue::Int(n),
                        ValueRef::Real(f) => SqlValue::Real(f),
                        ValueRef::Text(t) => {
                            let s = std::str::from_utf8(t)
                                .map_err(|_| "flclash_db_invalid".to_string())?;
                            SqlValue::Text(s.to_owned())
                        }
                        ValueRef::Blob(b) => SqlValue::Blob(b.to_vec()),
                    };
                    map.insert(col.clone(), val);
                }
                out.push(map);
            }
            Ok(out)
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod imp {
    use super::SqlValue;
    use std::collections::BTreeMap;

    pub struct SqliteDb;

    impl SqliteDb {
        pub fn open(_bytes: &[u8]) -> Result<Self, String> {
            Err("flclash_unsupported".into())
        }

        pub fn has_table(&self, _name: &str) -> bool {
            false
        }

        pub fn read_table(&self, _name: &str) -> Result<Vec<BTreeMap<String, SqlValue>>, String> {
            Err("flclash_unsupported".into())
        }
    }
}

pub use imp::SqliteDb;

/// Builds a real SQLite 3 database in bytes for tests using `rusqlite`.
#[cfg(all(
    any(test, feature = "test-support"),
    any(target_os = "macos", target_os = "linux")
))]
pub mod test_builder {
    use super::SqlValue;
    use rusqlite::{Connection, types::Value};

    #[allow(clippy::type_complexity)]
    pub fn build_db(tables: &[(&str, &str, Vec<(i64, Vec<SqlValue>)>)]) -> Vec<u8> {
        let file = tempfile::NamedTempFile::new().expect("temp sqlite file");
        let conn = Connection::open(file.path()).expect("open temp sqlite");
        for (name, ddl, rows) in tables {
            conn.execute(ddl, []).expect("create table");
            for (rowid, values) in rows {
                let placeholders = (0..values.len())
                    .map(|i| format!("?{}", i + 1))
                    .collect::<Vec<_>>()
                    .join(", ");
                let sql = format!("INSERT INTO \"{name}\" VALUES ({placeholders})");
                let params: Vec<Value> = values
                    .iter()
                    .enumerate()
                    .map(|(idx, v)| match v {
                        // In legacy tests, col 0 is NULL when INTEGER PRIMARY KEY uses rowid.
                        SqlValue::Null if idx == 0 => Value::Integer(*rowid),
                        SqlValue::Null => Value::Null,
                        SqlValue::Int(n) => Value::Integer(*n),
                        SqlValue::Real(f) => Value::Real(*f),
                        SqlValue::Text(s) => Value::Text(s.clone()),
                        SqlValue::Blob(b) => Value::Blob(b.clone()),
                    })
                    .collect();
                conn.execute(&sql, rusqlite::params_from_iter(params))
                    .expect("insert row");
            }
        }
        drop(conn);
        std::fs::read(file.path()).expect("read sqlite bytes")
    }
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod tests {
    use super::*;

    #[test]
    fn reads_profiles_and_scripts_from_flclash_style_sqlite() {
        let db_bytes = test_builder::build_db(&[
            (
                "profiles",
                r#"CREATE TABLE "profiles" ("id" INTEGER NOT NULL, "type" TEXT NOT NULL, "label" TEXT NOT NULL, "url" TEXT NOT NULL, "auto_update_duration_millis" INTEGER NOT NULL, "auto_update" INTEGER NOT NULL, "order" INTEGER NULL, PRIMARY KEY ("id"))"#,
                vec![(
                    1,
                    vec![
                        SqlValue::Null,
                        SqlValue::Text("url".into()),
                        SqlValue::Text("Airport A".into()),
                        SqlValue::Text("https://example.test/sub.yaml".into()),
                        SqlValue::Int(3_600_000),
                        SqlValue::Int(1),
                        SqlValue::Int(0),
                    ],
                )],
            ),
            (
                "scripts",
                r#"CREATE TABLE "scripts" ("id" INTEGER NOT NULL, "label" TEXT NOT NULL, "url" TEXT NULL, "order" INTEGER NULL, PRIMARY KEY ("id"))"#,
                vec![(
                    7,
                    vec![
                        SqlValue::Null,
                        SqlValue::Text("My Script".into()),
                        SqlValue::Null,
                        SqlValue::Int(2),
                    ],
                )],
            ),
        ]);
        let db = SqliteDb::open(&db_bytes).expect("valid sqlite");
        assert!(db.has_table("profiles"));
        assert!(db.has_table("scripts"));
        assert!(!db.has_table("missing"));
        let profiles = db.read_table("profiles").expect("read profiles");
        assert_eq!(profiles.len(), 1);
        assert_eq!(profiles[0]["id"], SqlValue::Int(1));
        assert_eq!(profiles[0]["label"], SqlValue::Text("Airport A".into()));
        let scripts = db.read_table("scripts").expect("read scripts");
        assert_eq!(scripts.len(), 1);
        assert_eq!(scripts[0]["id"], SqlValue::Int(7));
    }

    #[test]
    fn rejects_corrupted_sqlite_bytes() {
        assert_eq!(
            SqliteDb::open(b"SQLite format 3\0synthetic")
                .err()
                .as_deref(),
            Some("flclash_db_invalid")
        );
    }
}
