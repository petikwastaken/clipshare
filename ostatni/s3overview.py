import os
import sys
from dotenv import load_dotenv
import boto3
from botocore.exceptions import ClientError

# 1. Načtení proměnných z .env souboru
load_dotenv()

R2_ENDPOINT = os.getenv("R2_ENDPOINT")
R2_ACCESS_KEY = os.getenv("R2_ACCESS_KEY")
R2_SECRET_KEY = os.getenv("R2_SECRET_KEY")
R2_BUCKET = os.getenv("R2_BUCKET")

# Kontrola, zda máme všechny potřebné údaje
if not all([R2_ENDPOINT, R2_ACCESS_KEY, R2_SECRET_KEY, R2_BUCKET]):
    print("❌ Chyba: V .env souboru chybí některé R2 konfigurace!")
    sys.exit(1)

# 2. Inicializace S3 klientského připojení pro Cloudflare R2
s3_client = boto3.client(
    "s3",
    endpoint_url=R2_ENDPOINT,
    aws_access_key_id=R2_ACCESS_KEY,
    aws_secret_access_key=R2_SECRET_KEY,
)

print(f"🔍 Kontroluji bucket '{R2_BUCKET}' na nedokončené multiparty...")

try:
    # 3. Načtení rozdělaných uploadů
    response = s3_client.list_multipart_uploads(Bucket=R2_BUCKET)
    uploads = response.get('Uploads', [])

    if not uploads:
        print("\n✅ Vše čisté! V bucketu nejsou žádné nedokončené multipart uploady.")
        input("\nStiskni Enter pro ukončení...")
        sys.exit(0)

    # 4. Přehledný výpis nalezených uploadů
    print(f"\nFound {len(uploads)} unfinished multipart upload(s):")
    print("-" * 80)
    
    for idx, upload in enumerate(uploads, 1):
        print(f" [{idx}] Soubor (Key): {upload['Key']}")
        print(f"     ID nahrávání: {upload['UploadId']}")
        print(f"     Iniciováno  : {upload['Initiated']}")
        print("-" * 80)

    # 5. Interaktivní volba pro uživatele
    choice = input("\nChceš VŠECHNY tyto nedokončené uploady smazat? (y + Enter = SMAZAT / pouze Enter = ZRUŠIT): ").strip().lower()

    if choice == 'y':
        print("\nPracuji na tom...")
        deleted_count = 0
        
        for upload in uploads:
            try:
                s3_client.abort_multipart_upload(
                    Bucket=R2_BUCKET,
                    Key=upload['Key'],
                    UploadId=upload['UploadId']
                )
                print(f"🗑️ Smazáno: {upload['Key']} ({upload['UploadId'][:10]}...)")
                deleted_count += 1
            except ClientError as e:
                print(f"❌ Selhalo smazání pro {upload['Key']}: {e}")
        
        print(f"\n✨ Hotovo. Bylo úspěšně vyčištěno {deleted_count} uploadů.")
    else:
        print("\n❌ Akce zrušena. Nic nebylo smazáno.")

except ClientError as e:
    print(f"❌ Došlo k chybě při komunikaci s Cloudflare R2: {e}")

input("\nStiskni Enter pro ukončení...")
