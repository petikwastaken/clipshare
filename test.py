import os
import psycopg
from dotenv import load_dotenv
import time as t
from psycopg_pool import ConnectionPool
from psycopg.rows import dict_row
import atexit
load_dotenv()
DATABASE_URL = os.environ["DATABASE_URL"]
pool = ConnectionPool(
    conninfo=DATABASE_URL,
    min_size=1,       # Šetří paměť na Azure (drží jen jedno trvalé spojení)
    max_size=10,      # Bezpečný strop, který nikdy nepřekročí limity databáze
    kwargs={"row_factory": dict_row}  # Výsledky budou rovnou jako čitelné slovníky (dict)
)
atexit.register(pool.close)

user = "akdjaojoianooaeje"
with pool.connection() as c:
    user = c.execute("SELECT * FROM sessions WHERE token_hash = %s", (user,)).fetchone()
print(user["token_hash"])
