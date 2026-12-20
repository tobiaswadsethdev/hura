-- What paying buys: free has one tracker, three filters, and a read an hour;
-- pro has no limits, a read a minute, and a read at once when a tracker's
-- webhook says something changed.

-- Whether a webhook makes the account due at once, or it waits for its read.
alter table plans add column instant boolean not null default true;

update plans set max_trackers = 1, max_filters = 3, min_read_seconds = 3600, instant = false
where id = 'free';
update plans set max_trackers = null, max_filters = null, min_read_seconds = 60, instant = true
where id = 'pro';
