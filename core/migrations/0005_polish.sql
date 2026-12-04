-- Why a clip's playback files could not be built. Cleared by a retry that
-- works.
alter table clip add column prep_error text;

-- The last failed import of an inbox file, shown until it is imported.
alter table inbox_file add column import_error text;
-- When hashing failed, so a file the recorder still had locked is tried
-- again later.
alter table inbox_file add column failed_at_ms integer;

-- Content the user removed from the library or chose to ignore. The inbox
-- hides files with these hashes so they do not come back as new.
create table dismissed (
  hash text primary key,
  name text not null,
  dismissed_at text not null
);
