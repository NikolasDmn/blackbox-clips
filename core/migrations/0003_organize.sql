-- Lookups for filtering the library by person and tag.
create index clip_person_person on clip_person(person_id);
create index clip_tag_tag on clip_tag(tag_id);
create index clip_game on clip(game_id);
