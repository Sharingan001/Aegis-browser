# libsqlite3-sys 0.36.0, changed

The one change: SQLite itself (`sqlite3/sqlite3.c`, `sqlite3.h` and `sqlite3ext.h`) is 3.54.1 and not
3.51.1. These three files are those of libsqlite3-sys 0.39.1, unchanged. SQLite before 3.54.0 can hand
out parts of the memory if somebody prepared its files (CVE-2026-119375, D-100).

Servo 0.9.0 cannot use the newer package. Parts for other systems and for SQLCipher were removed. Delete
this folder as soon as Servo asks for `rusqlite` 0.41 or newer.
