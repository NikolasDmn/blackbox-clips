-- Schema v1 from the design doc.
create table game   (id integer primary key, name text unique not null);
create table source (id integer primary key, path text unique not null);
create table person (id integer primary key, name text unique not null, aliases text);
create table tag    (id integer primary key, name text unique not null collate nocase);

create table clip (
  id integer primary key,
  game_id integer not null references game(id),
  name text not null,
  notes text default '',
  file_path text not null,
  content_hash text unique not null,
  recorded_at text,
  added_at text not null,
  duration_ms integer, width integer, height integer, fps real,
  container text, video_codec text,
  favourite integer not null default 0,
  baked_at text, original_hash text
);

create table audio_track (
  clip_id integer references clip(id) on delete cascade,
  idx integer,
  label text,
  codec text, channels integer,
  gain real not null default 1.0,
  muted integer not null default 0,
  primary key (clip_id, idx)
);

create table clip_person (clip_id integer references clip(id) on delete cascade, person_id integer references person(id), primary key (clip_id, person_id));
create table clip_tag    (clip_id integer references clip(id) on delete cascade, tag_id integer references tag(id),       primary key (clip_id, tag_id));

create table segment (
  clip_id integer references clip(id) on delete cascade,
  position integer,
  start_ms integer not null, end_ms integer not null,
  primary key (clip_id, position)
);

create table preset (
  id integer primary key, name text unique not null,
  width integer, height integer,
  fps real,
  codec text,
  video_kbps integer,
  audio_kbps integer,
  size_limit_mb real
);
create table setting (key text primary key, value text);

create table export (
  id integer primary key, clip_id integer references clip(id) on delete cascade,
  file_path text, created_at text, mode text, settings_json text
);
