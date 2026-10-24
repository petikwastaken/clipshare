import os
import random
from datetime import datetime, timezone, timedelta
import psycopg
from dotenv import load_dotenv  # <-- PŘIDAT TENTO IMPORT

# Načte proměnné ze souboru .env do systému
load_dotenv()  # <-- PŘIDAT TENTO ŘÁDEK
# Načtení připojovacího řetězce z proměnných prostředí
DATABASE_URL = os.environ.get("DATABASE_URL")

if not DATABASE_URL:
    raise ValueError("Chyba: Proměnná prostředí DATABASE_URL není nastavena!")

# Vzorek testovacích dat pro generování rozmanitého obsahu
SAMPLE_TITLES = ["Epic Clutch 1v4", "Funny Bug in Main Menu", "Speedrun World Record?", "Check this out!", "Wholesome moment", "Calculated plays"]
SAMPLE_DESCRIPTIONS = ["Tohle se mi povedlo včera večer.", "Vůbec nechápu, jak se to stalo lol.", "Záznam z komunitního streamu.", None]
SAMPLE_APPS = ["web_upload", "discord_bot", "desktop_app", None]

def generate_sample_clips(count=5):
    clips = []
    base_time = datetime.now(timezone.utc)
    
    for i in range(count):
        # Generujeme náhodné, ale validní hodnoty odpovídající schématu
        owner_discord_uid = "0"
        title = random.choice(SAMPLE_TITLES) + f" #{i+1}"
        description = random.choice(SAMPLE_DESCRIPTIONS)
        storage_key = f"clips/raw_{random.randint(10000, 99999)}.mp4"
        thumbnail_key = f"thumbnails/thumb_{random.randint(10000, 99999)}.jpg" if random.choice([True, False]) else None
        
        # Časové úseky videa
        start_time = round(random.uniform(0.0, 60.0), 2)
        duration = round(random.uniform(5.0, 30.0), 2)
        end_time = start_time + duration if random.choice([True, False]) else None
        
        can_be_public = random.choice([True, False])
        uploaded_via = random.choice(SAMPLE_APPS)
        
        # Časové značky (Timestamptz)
        clipped_at = base_time - timedelta(days=random.randint(0, 7), hours=random.randint(0, 23))
        # uploaded_at necháme na výchozím now() z databáze, nebo můžeme poslat vlastní:
        uploaded_at = base_time - timedelta(hours=random.randint(0, 5))

        clips.append((
            owner_discord_uid, title, description, storage_key, thumbnail_key,
            duration, can_be_public, clipped_at, uploaded_via, uploaded_at,
            start_time, end_time
        ))
    return clips

def seed_database():
    # Generujeme 10 testovacích řádků
    test_data = generate_sample_clips(count=10)
    
    print("Připojování k databázi...")
    with psycopg.connect(DATABASE_URL) as conn:
        with conn.cursor() as c:
            # SQL dotaz pro hromadné vložení dat (id se generuje samo díky nextval)
            query = """
                INSERT INTO clips (
                    owner_discord_uid, title, description, storage_key, thumbnail_key,
                    duration, can_be_public, clipped_at, uploaded_via, uploaded_at,
                    start_time, end_time
                ) VALUES (%s, %s, %s, %s, %s, %s, %s, %s, %s, %s, %s, %s)
            """
            
            print(f"Vkládám {len(test_data)} testovacích záznamů do tabulky 'clips'...")
            c.executemany(query, test_data)
            
            # Potvrzení transakce
            conn.commit()
            print("✅ Data byla úspěšně vložena do databáze!")

if __name__ == "__main__":
    try:
        seed_database()
    except Exception as e:
        print(f"❌ Nastala chyba při plnění databáze: {e}")
