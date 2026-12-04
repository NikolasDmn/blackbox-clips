-- Track names a user chose for every clip of a game. New imports of that
-- game take them instead of the name in the file.
create table game_track_label (
  game_id integer not null references game(id) on delete cascade,
  idx integer not null,
  label text not null,
  primary key (game_id, idx)
);
