CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE apps (
  app_id INTEGER PRIMARY KEY, group_key TEXT NOT NULL UNIQUE, display_name TEXT NOT NULL,
  bundle_id TEXT, bundle_path TEXT, exec_path TEXT, team_id TEXT, signing INTEGER NOT NULL, signer_cn TEXT,
  category INTEGER NOT NULL, color_index INTEGER NOT NULL, color_override INTEGER,
  hidden INTEGER NOT NULL DEFAULT 0, first_seen_us INTEGER NOT NULL, last_seen_us INTEGER NOT NULL);
CREATE TABLE flows (
  flow_id INTEGER PRIMARY KEY, app_id INTEGER REFERENCES apps(app_id),
  proto INTEGER NOT NULL, local_ip BLOB NOT NULL, local_port INTEGER NOT NULL,
  remote_ip BLOB NOT NULL, remote_port INTEGER NOT NULL,
  host TEXT, name_source INTEGER NOT NULL, registrable TEXT,
  country TEXT, city TEXT, asn INTEGER, lat REAL, lon REAL,
  first_seen_us INTEGER NOT NULL, last_seen_us INTEGER NOT NULL,
  bytes_out INTEGER NOT NULL, bytes_in INTEGER NOT NULL, pkts_out INTEGER NOT NULL, pkts_in INTEGER NOT NULL,
  initiator INTEGER NOT NULL, path INTEGER NOT NULL, iface TEXT,
  tls_version INTEGER, alpn TEXT, sni_status INTEGER, ech INTEGER,
  risk_score INTEGER NOT NULL, risk_level INTEGER NOT NULL, flags INTEGER NOT NULL);
CREATE INDEX flows_by_time ON flows(last_seen_us);
CREATE INDEX flows_by_app ON flows(app_id, last_seen_us);
CREATE TABLE minute_stats (
  minute INTEGER NOT NULL, app_id INTEGER NOT NULL, country TEXT NOT NULL DEFAULT '',
  bytes_out INTEGER NOT NULL, bytes_in INTEGER NOT NULL, flows INTEGER NOT NULL,
  PRIMARY KEY (minute, app_id, country)) WITHOUT ROWID;
CREATE TABLE alerts (
  alert_id INTEGER PRIMARY KEY, dedup_key TEXT NOT NULL, category INTEGER NOT NULL, level INTEGER NOT NULL,
  score INTEGER NOT NULL, signals_json TEXT NOT NULL, app_id INTEGER, dest_label TEXT NOT NULL,
  country TEXT, asn INTEGER, first_seen_us INTEGER NOT NULL, last_seen_us INTEGER NOT NULL,
  hit_count INTEGER NOT NULL, status INTEGER NOT NULL, example_flow INTEGER);
CREATE INDEX alerts_by_key ON alerts(dedup_key, last_seen_us);
CREATE TABLE trust_rules (
  rule_id INTEGER PRIMARY KEY, scope INTEGER NOT NULL, app_id INTEGER, country TEXT, registrable TEXT,
  asn INTEGER, signal TEXT, team_id TEXT, created_us INTEGER NOT NULL, note TEXT);
CREATE TABLE baseline (
  app_id INTEGER NOT NULL, kind INTEGER NOT NULL, value TEXT NOT NULL,
  first_seen_us INTEGER NOT NULL, last_seen_us INTEGER NOT NULL, flows INTEGER NOT NULL, bytes INTEGER NOT NULL,
  PRIMARY KEY (app_id, kind, value)) WITHOUT ROWID;
CREATE TABLE identity_cache (
  path TEXT PRIMARY KEY, dev INTEGER NOT NULL, ino INTEGER NOT NULL, mtime_ns INTEGER NOT NULL,
  size INTEGER NOT NULL, result_json TEXT NOT NULL, checked_us INTEGER NOT NULL);
CREATE TABLE tracker_lists (
  list_id INTEGER PRIMARY KEY, kind INTEGER NOT NULL, source TEXT NOT NULL, enabled INTEGER NOT NULL,
  etag TEXT, last_modified TEXT, updated_us INTEGER, entries INTEGER NOT NULL DEFAULT 0);
INSERT INTO meta(key,value) VALUES('schema_version','1');
