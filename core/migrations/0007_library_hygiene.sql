-- Clips removed from the library. The file sits in trash/clips and `data`
-- holds the clip's details (tags, people, cuts, mix) so Restore brings
-- them back.
create table trashed (
  id integer primary key,
  name text not null,
  game text not null,
  file text,
  size_bytes integer,
  removed_at text not null,
  data text not null
);

-- Set when the clip's library file is gone, cleared when it is back.
alter table clip add column file_missing integer not null default 0;
