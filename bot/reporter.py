"""
Sending voice channel reports and the member list to the backend.

Main idea: the bot doesn't send "what changed", it always sends the WHOLE current state
of the server (who is in which voice channel, if they're deafened and what they play).
The backend saves each report as a "snapshot" with a time. When one report
gets lost, the next one fixes it.

Limit of one report per 15 s:

    change -> have 15 s passed since the last report?
              yes -> read the server state and send it right away
              no  -> schedule it for when the 15 s pass
                     (other changes in the meantime don't schedule anything,
                     they just wait for this scheduled report)

The state is only read right before sending, so the scheduled report also picks up
changes that came in the meantime. No change gets lost, a few quick changes
(e.g. join + deafen within 5 s) are just merged into one report.
Even spam (100x deafen in a second) won't overload anything: at most one report is waiting.
"""

import asyncio
import logging
import time

import aiohttp
import discord

import config

log = logging.getLogger("clipshare.reporter")


# ==============================================================================
# Building the JSON
# ==============================================================================
def current_games(member: discord.Member) -> list[dict]:
    """Returns the games the member is playing right now: [{"id": ..., "name": ...}].

    It's a list because Discord can show more activities at once (e.g. CS2
    and Wallpaper Engine with it). The backend decides which games get tagged.

    `id` is the application ID from Discord. Only games that Discord knows have it
    (rich presence). A game added by hand or recognized only by its process name
    has no ID (`None`), that's why we send the name too.
    """
    games = []
    for activity in member.activities:
        if activity.type == discord.ActivityType.playing:
            # discord.Game (without rich presence) doesn't have the application_id attribute at all.
            app_id = getattr(activity, "application_id", None)
            games.append({
                "id": str(app_id) if app_id else None,
                "name": activity.name,
            })
    return games


def is_muted(voice: discord.VoiceState | None) -> bool:
    """Muted mic, either by themselves (self_mute) or by a moderator (mute).

    Careful: a deafened person always has their mic off, even though
    Discord doesn't set `self_mute` for them. That's why deafen counts too.
    """
    return bool(voice and (voice.mute or voice.self_mute)) or is_deafened(voice)


def is_deafened(voice: discord.VoiceState | None) -> bool:
    """Deafened (can't hear others), either by themselves (self_deaf) or by a moderator (deaf)."""
    return bool(voice and (voice.deaf or voice.self_deaf))


def build_payload(guild: discord.Guild) -> dict:
    """Builds the JSON for /bot/reportactivity from the current state of the whole server.

    One record in `users` = one person in a voice channel. Whoever isn't in `users`
    isn't in voice. An empty list = nobody is in voice.
    The AFK channel is a channel like any other (the backend only compares who was
    in the same channel as the clip author).

    We send IDs as strings because Discord IDs are bigger than what
    JavaScript can store exactly in a number (the rest of the API does it too).
    """
    users = []
    for channel in guild.voice_channels + guild.stage_channels:
        for member in channel.members:
            # We don't care about other bots (music ones etc.).
            if member.bot:
                continue

            users.append({
                "discord_uid": str(member.id),
                "channel_id": str(channel.id),
                "muted": is_muted(member.voice),
                "deafened": is_deafened(member.voice),
                "games": current_games(member),
            })

    # The backend adds the report time by itself (when saving), so we don't send it.
    return {"users": users}


def build_members_payload(guild: discord.Guild) -> dict:
    """Builds the JSON for /bot/members: all server members (without bots).

    The backend overwrites the `discord_members` table with it. We always send
    the whole list, not just the changes, so it can't get out of sync.
    """
    members = []
    for member in guild.members:
        if member.bot:
            continue
        members.append({
            "discord_uid": str(member.id),
            "username": member.name,
            # display_name = nickname on the server, otherwise global name, otherwise username.
            "nickname": member.display_name,
            # display_avatar = server avatar, otherwise their own, otherwise the default one.
            "avatar_url": member.display_avatar.replace(size=128, static_format="png").url,
        })
    return {"members": members}


# ==============================================================================
# Readable errors from the backend
# ==============================================================================
# The backend is behind a Cloudflare Tunnel. When the backend or `cloudflared` isn't running,
# Cloudflare answers instead of the backend: with a 5xx code and a whole HTML page.
# We don't want that in the log, just a short explanation.
CLOUDFLARE_ERRORS = {
    502: "Cloudflare: backend za tunelem neodpovídá (502)",
    503: "Cloudflare: služba je nedostupná (503)",
    504: "Cloudflare: backend neodpověděl včas (504)",
    521: "Cloudflare: backend odmítl spojení (521)",
    522: "Cloudflare: spojení s backendem vypršelo (522)",
    523: "Cloudflare: backend je nedosažitelný (523)",
    524: "Cloudflare: backend neodpověděl včas (524)",
    530: "Cloudflare: tunel není připojený, neběží `cloudflared` nebo backend (530)",
}


async def describe_error(response: aiohttp.ClientResponse) -> str:
    """Short description of an error response for the log (without HTML pages)."""
    known = CLOUDFLARE_ERRORS.get(response.status)
    if known:
        return known

    # The backend returns errors as JSON {"error": "..."}.
    if response.content_type == "application/json":
        try:
            data = await response.json()
            if isinstance(data, dict) and "error" in data:
                return f"{response.status}: {data['error']}"
        except (aiohttp.ContentTypeError, ValueError):
            pass

    # Anything else (HTML, empty response): just the code and its name.
    return f"{response.status} {response.reason or ''}".strip()


# ==============================================================================
# Sending to the backend with the 15 s limit
# ==============================================================================
class ThrottledSender:
    """Sends one kind of data (reports or the member list) at most once per 15 s.

    `path` is the path on the backend, `build` is a function that builds the JSON from the server.
    The bot has two of these senders, each with its own limit, so that a member change
    doesn't delay a voice report and the other way around.
    """

    def __init__(self, client: discord.Client, path: str, build):
        self.client = client
        self.path = path
        self.build = build
        self.session: aiohttp.ClientSession | None = None

        # Time of the last send (time.monotonic(), not the system clock,
        # so a time change doesn't break it).
        self.last_sent: float = 0.0

        # Scheduled send that is still waiting (or None).
        self.pending: asyncio.Task | None = None

    def something_changed(self):
        """Call this whenever something changes. It decides by itself when to send."""
        # Is a scheduled send already waiting? It only reads the state when sending,
        # so it will pick up this change too. Nothing to do.
        if self.pending is not None:
            return

        elapsed = time.monotonic() - self.last_sent
        wait = max(0, config.REPORT_INTERVAL_SECONDS - elapsed)

        self.pending = asyncio.create_task(self._send_later(wait))

    async def _send_later(self, wait: float):
        try:
            # Repeat until the send works. `pending` is set the whole
            # time, so changes in the meantime don't schedule anything else: every
            # attempt reads the server state again and picks them up.
            failures = 0
            while True:
                if wait > 0:
                    log.debug("%s za %.1f s", self.path, wait)
                    await asyncio.sleep(wait)

                guild = self.client.get_guild(config.DISCORD_GUILD_ID)
                if guild is None:
                    return

                # Only read the state now, right before sending.
                sent = await self._post(self.build(guild))
                self.last_sent = time.monotonic()
                if sent:
                    if failures:
                        log.info("Backend je zase dostupný (%s).", self.path)
                    return

                # It failed: next attempt in 15 s, then 30 s, 60 s...
                # at most the interval of the regular sync.
                failures += 1
                wait = min(config.REPORT_INTERVAL_SECONDS * 2 ** (failures - 1), config.RESYNC_MINUTES * 60)
                log.info("%s zkusím znovu za %.0f s.", self.path, wait)
        finally:
            # However it ends, free the slot for the next scheduling.
            self.pending = None

    async def _post(self, payload: dict) -> bool:
        """Sends JSON to the backend. Returns True when the backend accepted it."""
        url = f"{config.BACKEND_URL}{self.path}"
        try:
            # ssl=True: the backend's certificate has to be verified (we only allow
            #   self-signed in test mode).
            # allow_redirects=False: if the backend (or someone pretending to be it) answered
            #   with a redirect elsewhere, the bot won't send the key in the header there.
            async with self.session.post(
                url,
                json=payload,
                ssl=not config.DEV_MODE,
                allow_redirects=False,
            ) as response:
                if response.status >= 300:
                    log.warning("Backend odmítl %s: %s", self.path, await describe_error(response))
                    return False
                log.info("Odesláno %s", self.path)
                return True
        except (aiohttp.ClientError, asyncio.TimeoutError) as error:
            # The backend isn't running or doesn't respond (internet down, DNS...).
            log.warning("%s se nepodařilo odeslat: %s", self.path, error or type(error).__name__)
            return False


class Backend:
    """Connection to the backend: one HTTP session and two senders."""

    def __init__(self, client: discord.Client):
        self.session: aiohttp.ClientSession | None = None
        self.voice = ThrottledSender(client, "/bot/reportactivity", build_payload)
        self.members = ThrottledSender(client, "/bot/members", build_members_payload)

    async def start(self):
        """Opens the HTTP session. Called once when the bot starts."""
        session = aiohttp.ClientSession(
            headers={
                "Authorization": f"Bearer {config.BOT_API_TOKEN}",
                # Our own User-Agent so the bot is easy to spot in the logs (and in Cloudflare).
                "User-Agent": "ClipshareBot/1.0",
            },
            timeout=aiohttp.ClientTimeout(total=10),
        )
        self.voice.session = session
        self.members.session = session
        self.session = session

    async def get_stats(self) -> dict | None:
        """Stats from the backend (GET /bot/stats), e.g. {"clips": 248}.

        Called by the /clipshare command. When the backend doesn't respond within 2 s,
        it returns None and the message is sent without the stats.
        """
        try:
            async with self.session.get(
                f"{config.BACKEND_URL}/bot/stats",
                ssl=not config.DEV_MODE,
                allow_redirects=False,
                timeout=aiohttp.ClientTimeout(total=2),
            ) as response:
                if response.status != 200:
                    log.warning("Backend odmítl /bot/stats: %s", await describe_error(response))
                    return None
                return await response.json()
        except (aiohttp.ClientError, asyncio.TimeoutError, ValueError) as error:
            log.warning("Statistiky se nepodařilo načíst: %s", error)
            return None

    async def close(self):
        if self.session:
            await self.session.close()
