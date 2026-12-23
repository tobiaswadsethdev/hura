-- A tracker that said it was being asked too often is left alone until
-- `held_until`; `held_strikes` is how many times in a row it has said so,
-- which doubles the wait each time.

alter table trackers add column held_until timestamptz;
alter table trackers add column held_strikes integer not null default 0;
