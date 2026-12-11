# Test scripts

Small stand-alone scripts for checking a deployment. They read the same `.env` as the backend (run them from the folder that contains it, or copy the values), and need `pip install -r backend/requirements.txt`.

| Script | What it does |
|---|---|
| `db_test.py` | Connects to `DATABASE_URL`, prints `users` and `sessions` and how long it took. |
| `db_test_pooled.py` | Same query repeated with a connection pool, to compare the speed. |
| `s3_test.py` | Walks through everything Clipshare needs from your S3 storage: access, upload, download, presigned GET and PUT, list, delete. Run it after setting up a new bucket. |
| `s3_multipart_cleanup.py` | Lists unfinished multipart uploads (they are billed as storage) and optionally aborts them. |
