"""Run the same queries repeatedly through a connection pool and time each round.

Usage: python db_test_pooled.py   (needs DATABASE_URL in .env)
"""
import os
import time

from dotenv import load_dotenv
from psycopg_pool import ConnectionPool

load_dotenv()

DATABASE_URL = os.environ["DATABASE_URL"]
ROUNDS = 10

print("Opening the connection pool...")

with ConnectionPool(DATABASE_URL, min_size=1, max_size=20) as pool:
    for i in range(1, ROUNDS + 1):
        start = time.time()
        with pool.connection() as conn:
            conn.execute("SELECT * FROM users").fetchall()
            conn.execute("SELECT * FROM sessions").fetchall()
        print(f"Round {i} took {time.time() - start:.4f} s")

print("\nDone. The pool was closed.")
