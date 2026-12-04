-- Which job made an export, so a finished export job can show its file.
alter table export add column job_id integer;
