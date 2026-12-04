-- Presets the app ships cannot be changed or deleted; copies of them can.
alter table preset add column builtin integer not null default 0;
update preset set builtin = 1;
