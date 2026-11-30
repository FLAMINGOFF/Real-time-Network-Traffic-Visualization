use crate::FlowRow;
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::net::IpAddr;
use std::path::Path;

pub(crate) struct Store {
    db: Connection,
    pub read_only: bool,
}
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn ip_bytes(ip: IpAddr) -> Vec<u8> {
    match ip {
        IpAddr::V4(v) => v.octets().to_vec(),
        IpAddr::V6(v) => v.octets().to_vec(),
    }
}
impl Store {
    pub fn open(dir: &Path) -> Result<Self, String> {
        std::fs::create_dir_all(dir).map_err(err)?;
        let path = dir.join("netglobe.sqlite");
        #[cfg(unix)]
        {
            use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).map_err(err)?;
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .mode(0o600)
                .open(&path)
                .map_err(err)?;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).map_err(err)?;
        }
        let mut db = Connection::open(&path).map_err(err)?;
        let has_meta: bool = db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='meta')",
                [],
                |r| r.get(0),
            )
            .map_err(err)?;
        if has_meta {
            let version: String = db
                .query_row(
                    "SELECT value FROM meta WHERE key='schema_version'",
                    [],
                    |r| r.get(0),
                )
                .map_err(err)?;
            if version.parse::<u32>().map_err(err)? > 1 {
                drop(db);
                return Ok(Self {
                    db: Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
                        .map_err(err)?,
                    read_only: true,
                });
            }
        }
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON; PRAGMA auto_vacuum=INCREMENTAL;").map_err(err)?;
        if !has_meta {
            let tx = db.transaction().map_err(err)?;
            tx.execute_batch(include_str!("store/migrations/0001_initial.sql"))
                .map_err(err)?;
            tx.commit().map_err(err)?;
        }
        Ok(Self {
            db,
            read_only: false,
        })
    }
    pub fn identities(&self) -> Result<(u64, BTreeMap<String, u32>), String> {
        let max = self
            .db
            .query_row("SELECT COALESCE(MAX(flow_id),0)+1 FROM flows", [], |r| {
                r.get(0)
            })
            .map_err(err)?;
        let mut st = self
            .db
            .prepare("SELECT group_key,app_id FROM apps")
            .map_err(err)?;
        let apps = st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(err)?
            .collect::<Result<_, _>>()
            .map_err(err)?;
        Ok((max, apps))
    }
    pub fn read_pref(&self, key: &str) -> Result<Option<Value>, String> {
        let value: Option<String> = self
            .db
            .query_row("SELECT value FROM meta WHERE key=?1", [key], |r| r.get(0))
            .optional()
            .map_err(err)?;
        value
            .map(|v| serde_json::from_str(&v).map_err(err))
            .transpose()
    }
    pub fn pref(&self, key: &str, value: &Value) -> Result<(), String> {
        if self.read_only {
            return Err("read_only".into());
        }
        self.db
            .execute(
                "INSERT OR REPLACE INTO meta(key,value) VALUES(?1,?2)",
                params![key, value.to_string()],
            )
            .map_err(err)?;
        Ok(())
    }
    pub fn save(&mut self, row: &FlowRow, settings: &Value) -> Result<(), String> {
        if self.read_only {
            return Ok(());
        }
        let keep = settings["retentionDays"].as_u64().unwrap_or(7);
        let tx = self.db.transaction().map_err(err)?;
        tx.execute("INSERT INTO apps(app_id,group_key,display_name,signing,category,color_index,first_seen_us,last_seen_us) VALUES(?1,?2,?3,0,0,?4,?5,?6) ON CONFLICT(app_id) DO UPDATE SET last_seen_us=excluded.last_seen_us",params![row.app_id,row.group_key,row.app,row.app_id%24,row.first_seen_us,row.last_seen_us]).map_err(err)?;
        if keep > 0 {
            let host = if settings["recordHostnames"].as_bool().unwrap_or(true) {
                row.host.as_deref()
            } else {
                None
            };
            let proto = match row.proto.as_str() {
                "TCP" => 6,
                "UDP" => 17,
                "ICMP" => 1,
                "ICMPv6" => 58,
                _ => 255,
            };
            tx.execute("INSERT INTO flows(flow_id,app_id,proto,local_ip,local_port,remote_ip,remote_port,host,name_source,registrable,country,city,asn,lat,lon,first_seen_us,last_seen_us,bytes_out,bytes_in,pkts_out,pkts_in,initiator,path,risk_score,risk_level,flags) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,0,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,0,0,?21,?22,0)",params![row.flow_id,row.app_id,proto,ip_bytes(row.local_ip),row.local_port,ip_bytes(row.remote_ip),row.remote_port,host,row.registrable,row.country,row.city,row.asn,row.lat,row.lon,row.first_seen_us,row.last_seen_us,row.bytes_up,row.bytes_down,row.pkts_up,row.pkts_down,row.score,match row.risk.as_str(){"low"=>1,"medium"=>2,"high"=>3,_=>0}]).map_err(err)?;
            tx.execute("INSERT INTO minute_stats(minute,app_id,country,bytes_out,bytes_in,flows) VALUES(?1,?2,?3,?4,?5,1) ON CONFLICT(minute,app_id,country) DO UPDATE SET bytes_out=bytes_out+excluded.bytes_out, bytes_in=bytes_in+excluded.bytes_in, flows=flows+1",params![row.last_seen_us/60_000_000,row.app_id,row.country.as_deref().unwrap_or(""),row.bytes_up,row.bytes_down]).map_err(err)?;
        }
        let cutoff = if keep == 0 {
            u64::MAX >> 1
        } else {
            row.last_seen_us
                .saturating_sub(keep.saturating_mul(super::DAY))
        };
        tx.execute("DELETE FROM flows WHERE last_seen_us<?1", [cutoff])
            .map_err(err)?;
        tx.execute(
            "DELETE FROM minute_stats WHERE minute<?1",
            [cutoff / 60_000_000],
        )
        .map_err(err)?;
        tx.commit().map_err(err)
    }
    pub fn minutes(&self, from: u64, to: u64, group: &str) -> Result<Value, String> {
        let column = if group == "country" {
            "country"
        } else {
            "app_id"
        };
        let sql = format!(
            "SELECT minute, CAST({column} AS TEXT), SUM(bytes_out), SUM(bytes_in), SUM(flows) FROM minute_stats WHERE minute BETWEEN ?1 AND ?2 GROUP BY minute,{column} ORDER BY minute,{column} LIMIT 10000"
        );
        let mut st = self.db.prepare(&sql).map_err(err)?;
        let rows=st.query_map(params![from/60_000_000,to/60_000_000],|r|Ok(json!({"minute":r.get::<_,u64>(0)?,"group":r.get::<_,String>(1)?,"bytesUp":r.get::<_,u64>(2)?,"bytesDown":r.get::<_,u64>(3)?,"flows":r.get::<_,u64>(4)?}))).map_err(err)?.collect::<Result<Vec<_>,_>>().map_err(err)?;
        Ok(json!(rows))
    }
    pub fn clear(&mut self) -> Result<(), String> {
        if self.read_only {
            return Err("read_only".into());
        }
        let tx = self.db.transaction().map_err(err)?;
        for table in [
            "flows",
            "minute_stats",
            "alerts",
            "trust_rules",
            "baseline",
            "identity_cache",
            "tracker_lists",
            "apps",
        ] {
            tx.execute(&format!("DELETE FROM {table}"), [])
                .map_err(err)?;
        }
        tx.execute("DELETE FROM meta WHERE key!='schema_version'", [])
            .map_err(err)?;
        tx.commit().map_err(err)?;
        self.db
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE); VACUUM;")
            .map_err(err)
    }
}
