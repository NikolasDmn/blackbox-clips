-- Shipped export presets. Users can edit them later.
insert into preset (name, height, fps, codec, video_kbps, audio_kbps, size_limit_mb) values
  ('Original', null, null, null, null, 160, null),
  ('High', 1080, 60, 'h264', 12000, 192, null),
  ('Discord', 720, 30, 'h264', null, 128, 20),
  ('Small', 480, 30, 'h264', null, 96, 8);
