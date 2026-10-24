import os
import psycopg
from dotenv import load_dotenv
import time as t

load_dotenv()

DATABASE_URL = os.environ.get("DATABASE_URL")
starttime = t.time()
with psycopg.connect(DATABASE_URL) as conn:
    print("=== USERS ===")
    users = conn.execute("SELECT * FROM users").fetchall()
    for user in users:
        print(user)

    print("\n=== SESSIONS ===")
    sessions = conn.execute("SELECT * FROM sessions").fetchall()
    for session in sessions:
        print(session)

print("It took: ", t.time()-starttime)