CREATE TABLE IF NOT EXISTS users (
  id INTEGER PRIMARY KEY, name TEXT, normalized TEXT UNIQUE, salt BLOB, verifier BLOB);
CREATE TABLE IF NOT EXISTS portraits (uid INTEGER PRIMARY KEY, avatar INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS photos (key TEXT PRIMARY KEY, uid INTEGER, image BLOB);
CREATE TABLE IF NOT EXISTS sessions (
  hash TEXT PRIMARY KEY, uid INTEGER, expires INT, seen INT, playing INT);
CREATE TABLE IF NOT EXISTS messages (
  id INTEGER PRIMARY KEY, channel TEXT, uid INT, body TEXT, sent INT);
CREATE TABLE IF NOT EXISTS admins (uid INTEGER PRIMARY KEY);
CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value INT);
CREATE TABLE IF NOT EXISTS guests (uid TEXT PRIMARY KEY, name TEXT);
CREATE TABLE IF NOT EXISTS links (uid INTEGER, site TEXT, handle TEXT, PRIMARY KEY (uid, site));
CREATE INDEX IF NOT EXISTS channel_idx ON messages(channel, id);
CREATE TABLE IF NOT EXISTS networks (
  id INTEGER PRIMARY KEY, uid INTEGER, name TEXT, digest TEXT UNIQUE, hidden INT, sent INT,
  games INT NOT NULL DEFAULT 0, rating REAL NOT NULL DEFAULT 2000, active INT NOT NULL DEFAULT 1);
CREATE TABLE IF NOT EXISTS network_pairs (a INTEGER, b INTEGER, games INT, ahead REAL, PRIMARY KEY (a, b));
INSERT OR IGNORE INTO networks (id, name) VALUES (-1, 'Expert bot'), (-2, 'Hard bot'), (-3, 'Medium bot');
CREATE TABLE IF NOT EXISTS network_games (id INTEGER PRIMARY KEY, played INT, expansions TEXT, seats TEXT, review BLOB);
CREATE TABLE IF NOT EXISTS network_kinds (id INTEGER, kind TEXT, games INT, ahead REAL, PRIMARY KEY (id, kind));
CREATE TABLE IF NOT EXISTS agent_accounts (uid INTEGER PRIMARY KEY, owner INTEGER, prompt TEXT NOT NULL DEFAULT '');
