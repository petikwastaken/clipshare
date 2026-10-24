# r2test.py — naučný skript pro Cloudflare R2 (S3-kompatibilní úložiště)
# Spuštění: .venv/bin/python r2test.py
# V .env potřebuješ: R2_ENDPOINT, R2_ACCESS_KEY, R2_SECRET_KEY, R2_BUCKET
#
# Každá sekce = jedna dovednost, kterou budeš potřebovat v clipshare.
# S3 jsem nikdy nedělal — projdi to shora dolů a čti komentáře.

import os
import boto3
import requests
from dotenv import load_dotenv
from botocore.exceptions import ClientError

load_dotenv()

ENDPOINT   = os.environ["R2_ENDPOINT"]
ACCESS_KEY = os.environ["R2_ACCESS_KEY"]
SECRET_KEY = os.environ["R2_SECRET_KEY"]
BUCKET     = os.environ["R2_BUCKET"]

# --- 1) KLIENT -------------------------------------------------------------
# region_name="auto" a endpoint_url jsou R2 specifika. Bez endpoint_url by
# se boto3 snažil připojit na AWS S3, ne na Cloudflare.
s3 = boto3.client(
    "s3",
    endpoint_url=ENDPOINT,
    aws_access_key_id=ACCESS_KEY,
    aws_secret_access_key=SECRET_KEY,
    region_name="auto",
)

# --- 2) OVĚŘENÍ PŘÍSTUPU ---------------------------------------------------
# head_bucket zjistí, že klíče vidí na bucket. (list_buckets by mohl selhat,
# když je token omezený jen na jeden bucket.)
print("=== 2) head_bucket:", BUCKET)
s3.head_bucket(Bucket=BUCKET)
print("   OK — klíče fungují")

# --- 3) UPLOAD (put_object) ------------------------------------------------
# Tohle je nahrání souboru. V clipshare sem poteče video a thumbnail.
KEY = "test/hello.txt"
s3.put_object(Bucket=BUCKET, Key=KEY, Body=b"Ahoj z clipshare!", ContentType="text/plain")
print("=== 3) nahráno:", KEY)

# --- 4) EXISTUJE? (head_object) --------------------------------------------
head = s3.head_object(Bucket=BUCKET, Key=KEY)
print("=== 4) velikost:", head["ContentLength"], "bajtů")

# --- 5) STAŽENÍ (get_object) -----------------------------------------------
data = s3.get_object(Bucket=BUCKET, Key=KEY)["Body"].read()
print("=== 5) staženo:", data)

# --- 6) PRESIGNED GET — JÁDRO PŘEHRÁVÁNÍ -----------------------------------
# Vygeneruje dočasný podepsaný odkaz (lokálně, žádný request na Cloudflare).
# Přesně tenhle odkaz vrací backend jako thumbnail_url a /video.
url = s3.generate_presigned_url(
    "get_object", Params={"Bucket": BUCKET, "Key": KEY}, ExpiresIn=60
)
print("=== 6) presigned GET (platná 60s):")
print("   ", url)
r = requests.get(url)   # requests není prohlížeč → CORS se ho netýká
print("   requests.get ->", r.status_code, r.text)

# --- 7) PRESIGNED PUT — JÁDRO UPLOADU Z PROHLÍŽEČE -------------------------
# Tohle je klíč k tomu, aby soubor šel z prohlížeče PŘÍMO do Cloudflare,
# bez průchodu přes tvůj Flask server.
put_url = s3.generate_presigned_url(
    "put_object", Params={"Bucket": BUCKET, "Key": "test/upload.txt"}, ExpiresIn=60
)
print("=== 7) presigned PUT (platná 60s):")
print("   ", put_url)
r = requests.put(put_url, data=b"nahrano pres presigned PUT")
print("   requests.put ->", r.status_code)

# --- 8) VÝPIS (list_objects_v2) --------------------------------------------
print("=== 8) objekty pod 'test/':")
for o in s3.list_objects_v2(Bucket=BUCKET, Prefix="test/").get("Contents", []):
    print("   ", o["Key"], o["Size"])

# --- 9) MAZÁNÍ (delete_object) ---------------------------------------------
s3.delete_object(Bucket=BUCKET, Key=KEY)
s3.delete_object(Bucket=BUCKET, Key="test/upload.txt")
print("=== 9) smazáno")

# --- 10) OŠETŘENÍ CHYBY: neexistující klíč ---------------------------------
# Takto backend pozná, že klip nemá soubor.
print("=== 10) get neexistujícího klíče")
try:
    s3.get_object(Bucket=BUCKET, Key="test/neexistuje.txt")
except ClientError as e:
    print("    chyceno:", e.response["Error"]["Code"])   # -> NoSuchKey