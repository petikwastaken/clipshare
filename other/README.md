# Test scripts

Small stand-alone scripts for checking a deployment. They read the same `.env` as the backend (run them from the folder that contains it, or copy the values), and need `pip install -r backend/requirements.txt`.

| Script | What it does |
|---|---|
| `db_test.py` | Connects to `DATABASE_URL`, prints `users` and `sessions` and how long it took. |
| `db_test_pooled.py` | Same query repeated with a connection pool, to compare the speed. |
| `s3_test.py` | Walks through everything Clipshare needs from your S3 storage: access, upload, download, presigned GET and PUT, list, delete. Run it after setting up a new bucket. |
| `s3_multipart_cleanup.py` | Lists unfinished multipart uploads (they are billed as storage) and optionally aborts them. |
| `db_backfill_clip_size.py` | **Writes to the database:** fills in the video size (`clips.size_bytes`) for clips uploaded before the column existed. Asks the storage for each one. Safe to run again; `--dry-run` only prints. |
| `db_seed_fake_clips.py` | **Writes to the database:** inserts 10 made-up clips without videos into `DATABASE_URL`. Never run it against a live instance. |
| `tunnel_test.py` | Tiny HTTPS server on port 8080 for checking Cloudflare Tunnel. Needs `cert.pem` and `key.pem` in the current folder. |
| `embed_test/` | Stand-alone Flask app for trying out how share links look in Discord. Has its own `requirements.txt`. |

`certifikaty-a-dev.md` is a note (in Czech) about the local certificates and `dev.sh`.
