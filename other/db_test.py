"""Print the users and sessions tables and measure how long it takes.

Usage: python db_test.py   (needs DATABASE_URL in .env)
"""
import os
import time

import psycopg
from dotenv import load_dotenv

load_dotenv()

DATABASE_URL = os.environ["DATABASE_URL"]

start = time.time()
with psycopg.connect(DATABASE_URL) as conn:
    print("=== USERS ===")
    for user in conn.execute("SELECT * FROM users").fetchall():
        print(user)

    print("\n=== SESSIONS ===")
    for session in conn.execute("SELECT * FROM sessions").fetchall():
        print(session)

print(f"\nIt took {time.time() - start:.4f} s")
