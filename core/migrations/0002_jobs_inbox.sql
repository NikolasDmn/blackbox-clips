-- Background jobs survive restarts. A job left "running" by a crash is
-- queued again on start.
create table job (
  id integer primary key,
  kind text not null,
  payload text not null,
  state text not null default 'queued',  -- queued, running, done, failed, cancelled
  progress real not null default 0,
  error text,
  created_at text not null,
  updated_at text not null
);
create index job_state on job(state);

-- Hashes of files seen in source folders, so a rescan does not hash
-- unchanged files again.
create table inbox_file (
  path text primary key,
  size integer not null,
  mtime_ms integer not null,
  hash text,
  error text
);

-- Cache bundle state per clip: 1 once proxy, audio and thumbnail exist.
alter table clip add column cache_ready integer not null default 0;
alter table clip add column size_bytes integer;
-- Where the clip was imported from, for the inbox.
alter table clip add column source_path text;
