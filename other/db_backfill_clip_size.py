"""Fill in clips.size_bytes for clips uploaded before the column existed.

Usage: python db_backfill_clip_size.py [--dry-run]
Needs DATABASE_URL, S3_ENDPOINT, S3_ACCESS_KEY, S3_SECRET_KEY, S3_BUCKET
(and S3_REGION) in .env. The column is added by deploy/updates/001_clip_size.sql.

Asks the storage for the size of every clip whose size_bytes is NULL and
writes it to the database. Only touches rows where it is NULL, so running it
again is safe. --dry-run prints the sizes and writes nothing.
"""
import os
import sys

import boto3
import psycopg
from botocore.config import Config
from botocore.exceptions import BotoCoreError, ClientError
from dotenv import load_dotenv

load_dotenv()

DRY_RUN = "--dry-run" in sys.argv
EMBED_LIMIT = 40 * 1024 * 1024  # same limit as the share page in backend/shares.py

s3 = boto3.client(
    "s3",
    endpoint_url=os.environ["S3_ENDPOINT"],
    aws_access_key_id=os.environ["S3_ACCESS_KEY"],
    aws_secret_access_key=os.environ["S3_SECRET_KEY"],
    region_name=os.environ.get("S3_REGION", "auto"),
    config=Config(signature_version="s3v4"),
)
bucket = os.environ["S3_BUCKET"]

done = missing = failed = too_big = 0

with psycopg.connect(os.environ["DATABASE_URL"]) as conn:
    rows = conn.execute(
        "SELECT id, storage_key FROM clips WHERE size_bytes IS NULL ORDER BY id"
    ).fetchall()
    print(f"{len(rows)} clips without a size{' (dry run, nothing is written)' if DRY_RUN else ''}")

    for clip_id, key in rows:
        try:
            size = s3.head_object(Bucket=bucket, Key=key)["ContentLength"]
        except ClientError as e:
            code = e.response.get("Error", {}).get("Code")
            if code in ("404", "NoSuchKey", "NotFound"):
                print(f"  clip {clip_id}: video {key} is not in storage, skipped")
                missing += 1
            else:
                print(f"  clip {clip_id}: storage error {code}, skipped")
                failed += 1
            continue
        except BotoCoreError as e:
            print(f"  clip {clip_id}: {e}, skipped")
            failed += 1
            continue

        if size > EMBED_LIMIT:
            too_big += 1
        print(f"  clip {clip_id}: {size / 1024 / 1024:.1f} MB{'  (too big for Discord, GIF only)' if size > EMBED_LIMIT else ''}")
        if not DRY_RUN:
            conn.execute(
                "UPDATE clips SET size_bytes = %s WHERE id = %s AND size_bytes IS NULL",
                (size, clip_id),
            )
            conn.commit()  # after each clip, so an interrupted run keeps its progress
        done += 1

print(f"Done: {done} sized ({too_big} over 40 MB), {missing} missing in storage, {failed} errors.")
