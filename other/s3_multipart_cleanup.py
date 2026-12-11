"""List unfinished multipart uploads in your bucket and optionally abort them.

Unfinished uploads (for example a browser closed in the middle of an upload)
stay in the bucket and count as stored data until they are aborted.

Usage: python s3_multipart_cleanup.py
Needs S3_ENDPOINT, S3_ACCESS_KEY, S3_SECRET_KEY, S3_BUCKET (and S3_REGION) in .env.
"""
import os
import sys

import boto3
from botocore.config import Config
from botocore.exceptions import ClientError
from dotenv import load_dotenv

load_dotenv()

ENDPOINT = os.getenv("S3_ENDPOINT")
ACCESS_KEY = os.getenv("S3_ACCESS_KEY")
SECRET_KEY = os.getenv("S3_SECRET_KEY")
BUCKET = os.getenv("S3_BUCKET")
REGION = os.getenv("S3_REGION", "auto")

if not all([ENDPOINT, ACCESS_KEY, SECRET_KEY, BUCKET]):
    sys.exit("Error: S3_ENDPOINT, S3_ACCESS_KEY, S3_SECRET_KEY or S3_BUCKET is missing in .env")

s3 = boto3.client(
    "s3",
    endpoint_url=ENDPOINT,
    aws_access_key_id=ACCESS_KEY,
    aws_secret_access_key=SECRET_KEY,
    region_name=REGION,
    config=Config(signature_version="s3v4"),
)

print(f"Checking bucket '{BUCKET}' for unfinished multipart uploads...")

try:
    uploads = s3.list_multipart_uploads(Bucket=BUCKET).get("Uploads", [])

    if not uploads:
        print("\nAll clean. There are no unfinished multipart uploads.")
        sys.exit(0)

    print(f"\nFound {len(uploads)} unfinished multipart upload(s):")
    print("-" * 80)
    for i, upload in enumerate(uploads, 1):
        print(f" [{i}] Key:       {upload['Key']}")
        print(f"     Upload ID: {upload['UploadId']}")
        print(f"     Started:   {upload['Initiated']}")
        print("-" * 80)

    answer = input("\nAbort ALL of them? (y + Enter = abort / Enter only = cancel): ").strip().lower()
    if answer != "y":
        print("\nCancelled. Nothing was deleted.")
        sys.exit(0)

    done = 0
    for upload in uploads:
        try:
            s3.abort_multipart_upload(Bucket=BUCKET, Key=upload["Key"], UploadId=upload["UploadId"])
            print(f"Aborted: {upload['Key']} ({upload['UploadId'][:10]}...)")
            done += 1
        except ClientError as e:
            print(f"Failed for {upload['Key']}: {e}")

    print(f"\nDone. {done} upload(s) aborted.")

except ClientError as e:
    print(f"Error while talking to the storage: {e}")
