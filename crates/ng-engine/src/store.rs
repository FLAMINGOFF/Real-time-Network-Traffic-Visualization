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
fn sql_uint(value: u64) -> Result<i64, String> {
    i64::try_from(value).map_err(err)
}
fn ip_bytes(ip: IpAddr) -> Vec<u8> {
    match ip {
        IpAddr::V4(v) => v.octets().to_vec(),
        IpAddr::V6(v) => v.octets().to_vec(),
    }
}
const SOURCES: &[&str] = &["none", "dns", "sni", "quicSni", "httpHost", "proxyRequest"];
const PATHS: &[&str] = &[
    "unknown",
    "direct",
    "vpn",
    "proxy",
    "forwarded",
    "loopback",
    "tunFakeIp",
    "privateRelay",
];
fn ordinal(names: &[&str], name: &str) -> u8 {
    names.iter().position(|s| *s == name).unwrap_or(0) as u8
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
        let mut db = {
            let _interval = ng_launch::Interval::sqlite_open();
            Connection::open(&path).map_err(err)?
        };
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
                let _interval = ng_launch::Interval::sqlite_open();
                return Ok(Self {
                    db: Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
                        .map_err(err)?,
                    read_only: true,
                });
            }
        }
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON; PRAGMA auto_vacuum=INCREMENTAL;").map_err(err)?;
        if !has_meta {
            let _interval = ng_launch::Interval::sqlite_migration();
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
                r.get::<_, i64>(0)
            })
            .map_err(err)?;
        let max = u64::try_from(max).map_err(err)?;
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
    pub fn update_settings(&self, settings: &Value, now: u64) -> Result<(), String> {
        if self.read_only {
            return Err("read_only".into());
        }
        let keep = settings["retentionDays"].as_u64().unwrap_or(7);
        let cutoff = if keep == 0 {
            i64::MAX
        } else {
            sql_uint(now.saturating_sub(keep.saturating_mul(super::DAY)))?
        };
        let tx = self.db.unchecked_transaction().map_err(err)?;
        tx.execute("DELETE FROM flows WHERE last_seen_us<?1", [cutoff])
            .map_err(err)?;
        tx.execute(
            "DELETE FROM minute_stats WHERE minute<?1",
            [cutoff / 60_000_000],
        )
        .map_err(err)?;
        tx.execute(
            "INSERT OR REPLACE INTO meta(key,value) VALUES('settings',?1)",
            [settings.to_string()],
        )
        .map_err(err)?;
        tx.commit().map_err(err)
    }
    pub fn maintenance(&self, now: u64, days: u64, vacuum: bool) -> Result<(), String> {
        if self.read_only {
            return Ok(());
        }
        let cutoff = sql_uint(now.saturating_sub(days.saturating_mul(super::DAY)))?;
        let tx = self.db.unchecked_transaction().map_err(err)?;
        tx.execute("DELETE FROM flows WHERE last_seen_us<?1", [cutoff])
            .map_err(err)?;
        tx.execute(
            "DELETE FROM minute_stats WHERE minute<?1",
            [cutoff / 60_000_000],
        )
        .map_err(err)?;
        tx.commit().map_err(err)?;
        if vacuum {
            self.db
                .execute_batch("PRAGMA incremental_vacuum")
                .map_err(err)?;
        }
        Ok(())
    }
    fn save_row(
        tx: &rusqlite::Transaction<'_>,
        row: &FlowRow,
        settings: &Value,
        now: u64,
    ) -> Result<(), String> {
        let keep = settings["retentionDays"].as_u64().unwrap_or(7);
        tx.execute("INSERT INTO apps(app_id,group_key,display_name,signing,category,color_index,first_seen_us,last_seen_us) VALUES(?1,?2,?3,0,0,?4,?5,?6) ON CONFLICT(app_id) DO UPDATE SET last_seen_us=excluded.last_seen_us",params![row.app_id,row.group_key,row.app,row.app_id%24,sql_uint(row.first_seen_us)?,sql_uint(row.last_seen_us)?]).map_err(err)?;
        if keep > 0 && row.last_seen_us >= now.saturating_sub(keep.saturating_mul(super::DAY)) {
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
            tx.execute("INSERT INTO flows(flow_id,app_id,proto,local_ip,local_port,remote_ip,remote_port,host,name_source,registrable,country,city,asn,lat,lon,first_seen_us,last_seen_us,bytes_out,bytes_in,pkts_out,pkts_in,initiator,path,risk_score,risk_level,flags,iface) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?23,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?24,?25,?21,?22,0,?26)",params![sql_uint(row.flow_id)?,row.app_id,proto,ip_bytes(row.local_ip),row.local_port,ip_bytes(row.remote_ip),row.remote_port,host,row.registrable,row.country,row.city,row.asn,row.lat,row.lon,sql_uint(row.first_seen_us)?,sql_uint(row.last_seen_us)?,sql_uint(row.bytes_up)?,sql_uint(row.bytes_down)?,sql_uint(row.pkts_up)?,sql_uint(row.pkts_down)?,row.score,match row.risk.as_str(){"low"=>1,"medium"=>2,"high"=>3,_=>0},ordinal(SOURCES,&row.name_source),match row.initiated_locally {Some(true)=>1,Some(false)=>2,None=>0},ordinal(PATHS,&row.path),row.iface]).map_err(err)?;
        }
        Ok(())
    }
    pub fn write_batch(
        &mut self,
        rows: &[FlowRow],
        minutes: &super::MinuteBatch,
        settings: &Value,
        now: u64,
        state: &[(&str, Value)],
    ) -> Result<(), String> {
        if self.read_only || (rows.is_empty() && minutes.is_empty() && state.is_empty()) {
            return Ok(());
        }
        let tx = self.db.transaction().map_err(err)?;
        for row in rows {
            Self::save_row(&tx, row, settings, now)?;
        }
        for &(key, ref value) in state {
            tx.execute(
                "INSERT OR REPLACE INTO meta(key,value) VALUES(?1,?2)",
                params![key, value.to_string()],
            )
            .map_err(err)?;
        }
        let keep = settings["retentionDays"].as_u64().unwrap_or(7);
        let earliest = now.saturating_sub(keep.saturating_mul(super::DAY)) / 60_000_000;
        {
            let mut st=tx.prepare_cached("INSERT INTO minute_stats(minute,app_id,country,bytes_out,bytes_in,flows) VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT(minute,app_id,country) DO UPDATE SET bytes_out=bytes_out+excluded.bytes_out, bytes_in=bytes_in+excluded.bytes_in, flows=flows+excluded.flows").map_err(err)?;
            for ((minute, app, country), [up, down, flows]) in minutes {
                if keep == 0 || *minute < earliest {
                    continue;
                }
                st.execute(params![
                    sql_uint(*minute)?,
                    app,
                    country,
                    sql_uint(*up)?,
                    sql_uint(*down)?,
                    sql_uint(*flows)?
                ])
                .map_err(err)?;
            }
        }
        tx.commit().map_err(err)
    }
    pub fn visit_history(
        &self,
        from: u64,
        to: u64,
        mut visit: impl FnMut(&FlowRow) -> Result<bool, String>,
    ) -> Result<(), String> {
        let mut st=self.db.prepare("SELECT f.flow_id,f.app_id,f.proto,f.local_ip,f.local_port,f.remote_ip,f.remote_port,f.host,f.registrable,f.country,f.city,f.asn,f.lat,f.lon,f.first_seen_us,f.last_seen_us,f.bytes_out,f.bytes_in,f.pkts_out,f.pkts_in,f.risk_score,f.risk_level,a.group_key,a.display_name,f.name_source,f.initiator,f.path,f.iface FROM flows f JOIN apps a ON f.app_id=a.app_id WHERE f.last_seen_us BETWEEN ?1 AND ?2 ORDER BY f.last_seen_us DESC,f.flow_id DESC").map_err(err)?;
        let mut rows = st
            .query(params![sql_uint(from)?, sql_uint(to)?])
            .map_err(err)?;
        while let Some(r) = rows.next().map_err(err)? {
            let uint = |i| {
                r.get::<_, i64>(i)
                    .map_err(err)
                    .and_then(|v| u64::try_from(v).map_err(err))
            };
            let ip = |i| -> Result<IpAddr, String> {
                let b = r.get::<_, Vec<u8>>(i).map_err(err)?;
                match b.len() {
                    4 => Ok(IpAddr::from(<[u8; 4]>::try_from(b.as_slice()).unwrap())),
                    16 => Ok(IpAddr::from(<[u8; 16]>::try_from(b.as_slice()).unwrap())),
                    _ => Err("invalid stored IP".into()),
                }
            };
            let key = crate::Key {
                proto: r.get(2).map_err(err)?,
                local: (ip(3)?, r.get::<_, u16>(4).map_err(err)?).into(),
                remote: (ip(5)?, r.get::<_, u16>(6).map_err(err)?).into(),
            };
            let geo = ng_geo::GeoInfo {
                country: r.get(9).map_err(err)?,
                city: r.get(10).map_err(err)?,
                asn: r.get(11).map_err(err)?,
                lat: r.get(12).map_err(err)?,
                lon: r.get(13).map_err(err)?,
                ..Default::default()
            };
            let mut f = crate::model::Flow::new(uint(0)?, key, uint(14)?, geo).row;
            f.app_id = r.get(1).map_err(err)?;
            f.host = r.get(7).map_err(err)?;
            f.registrable = r.get(8).map_err(err)?;
            f.last_seen_us = uint(15)?;
            f.bytes_up = uint(16)?;
            f.bytes_down = uint(17)?;
            f.pkts_up = uint(18)?;
            f.pkts_down = uint(19)?;
            f.score = r.get(20).map_err(err)?;
            f.risk = match r.get::<_, u8>(21).map_err(err)? {
                1 => "low",
                2 => "medium",
                3 => "high",
                _ => "none",
            }
            .into();
            f.group_key = r.get(22).map_err(err)?;
            f.app = r.get(23).map_err(err)?;
            f.name_source = SOURCES
                .get(usize::from(r.get::<_, u8>(24).map_err(err)?))
                .copied()
                .unwrap_or("none")
                .into();
            f.initiated_locally = match r.get::<_, u8>(25).map_err(err)? {
                1 => Some(true),
                2 => Some(false),
                _ => None,
            };
            f.path = PATHS
                .get(usize::from(r.get::<_, u8>(26).map_err(err)?))
                .copied()
                .unwrap_or("unknown")
                .into();
            f.iface = r.get(27).map_err(err)?;
            f.ended = true;
            f.tcp_state = if key.proto == 6 { "closed" } else { "none" }.into();
            if !visit(&f)? {
                break;
            }
        }
        Ok(())
    }
    pub fn minutes(&self, from: u64, to: u64, group: &str) -> Result<Value, String> {
        let column = if group == "country" {
            "country"
        } else {
            "app_id"
        };
        let sql = format!(
            "SELECT minute, CAST({column} AS TEXT), SUM(bytes_out), SUM(bytes_in), SUM(flows) FROM minute_stats WHERE minute BETWEEN ?1 AND ?2 GROUP BY minute,{column} ORDER BY minute,{column}"
        );
        let mut st = self.db.prepare(&sql).map_err(err)?;
        let rows=st.query_map(params![sql_uint(from/60_000_000)?,sql_uint(to/60_000_000)?],|r|Ok(json!({"minute":r.get::<_,i64>(0)?,"group":r.get::<_,String>(1)?,"bytesUp":r.get::<_,i64>(2)?,"bytesDown":r.get::<_,i64>(3)?,"flows":r.get::<_,i64>(4)?}))).map_err(err)?.collect::<Result<Vec<_>,_>>().map_err(err)?;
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
