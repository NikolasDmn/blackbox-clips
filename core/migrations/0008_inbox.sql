-- Length of an inbox file, read once it is hashed.
alter table inbox_file add column duration_ms integer;

-- Import new files from this folder without asking. Off unless chosen.
alter table source add column auto_import integer not null default 0;
