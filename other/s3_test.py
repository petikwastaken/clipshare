"""Check that your S3 storage works the way Clipshare needs it.

Usage: python s3_test.py
Needs S3_ENDPOINT, S3_ACCESS_KEY, S3_SECRET_KEY, S3_BUCKET (and S3_REGION) in .env.
Works with Backblaze B2, Cloudflare R2 and other S3-compatible storage.
Every step prints what it did. It only touches objects under test/ and deletes them.
"""
import os

import boto3
import requests
from botocore.config import Config
from botocore.exceptions import ClientError
from dotenv import load_dotenv

load_dotenv()

ENDPOINT = os.environ["S3_ENDPOINT"]
ACCESS_KEY = os.environ["S3_ACCESS_KEY"]
SECRET_KEY = os.environ["S3_SECRET_KEY"]
BUCKET = os.environ["S3_BUCKET"]
REGION = os.environ.get("S3_REGION", "auto")

# --- 1) Client --------------------------------------------------------------
# endpoint_url points boto3 at your provider instead of AWS. Signature v4 is
# needed for presigned URLs to work on every provider.
s3 = boto3.client(
    "s3",
    endpoint_url=ENDPOINT,
    aws_access_key_id=ACCESS_KEY,
    aws_secret_access_key=SECRET_KEY,
    region_name=REGION,
    config=Config(signature_version="s3v4"),
)

# --- 2) Access check --------------------------------------------------------
# head_bucket works even when the key is limited to a single bucket
# (list_buckets would fail in that case).
print("=== 2) head_bucket:", BUCKET)
s3.head_bucket(Bucket=BUCKET)
print("   OK, the keys work")

# --- 3) Upload (put_object) -------------------------------------------------
KEY = "test/hello.txt"
s3.put_object(Bucket=BUCKET, Key=KEY, Body=b"Hello from Clipshare!", ContentType="text/plain")
print("=== 3) uploaded:", KEY)

# --- 4) Does it exist? (head_object) ----------------------------------------
head = s3.head_object(Bucket=BUCKET, Key=KEY)
print("=== 4) size:", head["ContentLength"], "bytes")

# --- 5) Download (get_object) -----------------------------------------------
data = s3.get_object(Bucket=BUCKET, Key=KEY)["Body"].read()
print("=== 5) downloaded:", data)

# --- 6) Presigned GET: how videos are played --------------------------------
# A temporary signed link, created locally. The backend returns links like this
# as thumbnail_url and for the video.
url = s3.generate_presigned_url("get_object", Params={"Bucket": BUCKET, "Key": KEY}, ExpiresIn=60)
print("=== 6) presigned GET (valid 60 s):")
print("   ", url)
r = requests.get(url)  # requests is not a browser, so CORS does not apply
print("   requests.get ->", r.status_code, r.text)

# --- 7) Presigned PUT: how the browser uploads ------------------------------
# The browser sends the file straight to the storage, not through your server.
# This script cannot test CORS, only that the signed link is accepted.
put_url = s3.generate_presigned_url(
    "put_object", Params={"Bucket": BUCKET, "Key": "test/upload.txt"}, ExpiresIn=60
)
print("=== 7) presigned PUT (valid 60 s):")
print("   ", put_url)
r = requests.put(put_url, data=b"uploaded with a presigned PUT")
print("   requests.put ->", r.status_code)

# --- 8) List (list_objects_v2) ----------------------------------------------
print("=== 8) objects under 'test/':")
for obj in s3.list_objects_v2(Bucket=BUCKET, Prefix="test/").get("Contents", []):
    print("   ", obj["Key"], obj["Size"])

# --- 9) Delete (delete_object) ----------------------------------------------
s3.delete_object(Bucket=BUCKET, Key=KEY)
s3.delete_object(Bucket=BUCKET, Key="test/upload.txt")
print("=== 9) deleted")

# --- 10) Missing key --------------------------------------------------------
# This is how the backend notices that a clip has no file.
print("=== 10) get a key that does not exist")
try:
    s3.get_object(Bucket=BUCKET, Key="test/does-not-exist.txt")
except ClientError as e:
    print("    caught:", e.response["Error"]["Code"])  # NoSuchKey
