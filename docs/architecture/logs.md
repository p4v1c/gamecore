# Logs

The files are written by `backend/src/foundation/logs.rs`, and kept small by `log_files.rs`. `backend/src/logs/` holds the routes.

| Route | Does |
|---|---|
| `GET /api/logs` | how many files and bytes; empty ones do not count |
| `DELETE /api/logs` | deletes them all, and says what there was. One that a running game or a pack writes is emptied instead |
| `POST /api/logs/ui` | `{"message", "source"}`: an error the interface caught, in `logs/ui/ui.log` |

A report has 2000 letters at most, 300 for its source, and is written on one line: a line break in it could forge a second one.
