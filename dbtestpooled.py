import os
import psycopg
from psycopg_pool import ConnectionPool
from dotenv import load_dotenv
import time as t

load_dotenv()
DATABASE_URL = os.environ.get("DATABASE_URL")

print("Inicializace databázového poolu...")

# Vytvoříme pool a necháme ho otevřený pro celou sérii testů
with ConnectionPool(DATABASE_URL, min_size=1, max_size=20) as pool:
    t.sleep(2)
    # Provedeme 5 dotazů v řadě za sebou
    for i in range(1, 10):
        starttime = t.time()
        
        with pool.connection() as conn:
            # Spustíme rychlý dotaz na uživatele
            users = conn.execute("SELECT * FROM users").fetchall()
            
        duration = t.time() - starttime
        print(f"Dotaz č. {i} trval: {duration:.4f} s")

print("\nTest dokončen. Pool byl úspěšně uzavřen.")
