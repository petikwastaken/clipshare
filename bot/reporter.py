"""
Posílání reportů o hlasových kanálech a seznamu členů na backend.

Hlavní myšlenka: bot neposílá „co se změnilo“, ale vždy CELÝ aktuální stav
serveru (kdo je ve kterém hlasovém kanálu, jestli je ohlušený a co hraje).
Backend si každý report uloží jako „snímek“ s časem. Když se jeden report
ztratí, další ho opraví.

Omezení na jeden report za 15 s:

    změna → uběhlo od posledního reportu 15 s?
              ano → přečti stav serveru a pošli hned
              ne  → naplánuj odeslání na chvíli, kdy 15 s uběhne
                    (další změny mezitím už nic neplánují, jen počkají
                    na tenhle naplánovaný report)

Stav se čte až těsně před odesláním, takže naplánovaný report pobere
i změny, které přišly mezitím. Žádná změna se neztratí, jen se několik
rychlých změn (např. join + deafen do 5 s) spojí do jednoho reportu.
Ani spam (100× deafen za sekundu) nic nezahltí: čeká vždy nejvýš jeden report.
"""

import asyncio
import logging
import time

import aiohttp
import discord

import config

log = logging.getLogger("clipshare.reporter")


# ==============================================================================
# Sestavení JSONu
# ==============================================================================
def current_games(member: discord.Member) -> list[dict]:
    """Vrátí seznam her, které člen právě hraje: [{"id": ..., "name": ...}].

    Seznam, protože Discord umí ukázat víc aktivit naráz (např. CS2
    a k tomu Wallpaper Engine). Které hry se budou tagovat, rozhoduje backend.

    `id` je ID aplikace z Discordu. Mají ho jen hry, které Discord zná
    (rich presence). Hra přidaná ručně nebo rozpoznaná jen podle názvu
    procesu ID nemá (`None`) — proto posíláme i název.
    """
    games = []
    for activity in member.activities:
        if activity.type == discord.ActivityType.playing:
            # discord.Game (bez rich presence) atribut application_id vůbec nemá.
            app_id = getattr(activity, "application_id", None)
            games.append({
                "id": str(app_id) if app_id else None,
                "name": activity.name,
            })
    return games


def is_muted(voice: discord.VoiceState | None) -> bool:
    """Ztlumený mikrofon – sám (self_mute) nebo moderátorem (mute).

    Pozor: ohlušený člověk (deafen) má mikrofon vždycky vypnutý, i když
    Discord u něj `self_mute` nenastaví. Proto se počítá i ohlušení.
    """
    return bool(voice and (voice.mute or voice.self_mute)) or is_deafened(voice)


def is_deafened(voice: discord.VoiceState | None) -> bool:
    """Ohlušený (neslyší ostatní) – sám (self_deaf) nebo moderátorem (deaf)."""
    return bool(voice and (voice.deaf or voice.self_deaf))


def build_payload(guild: discord.Guild) -> dict:
    """Sestaví JSON pro /bot/reportactivity z aktuálního stavu celého serveru.

    Jeden záznam v `users` = jeden člověk v hlasovém kanálu. Kdo v `users`
    není, ve voicu není. Prázdný seznam = nikdo není ve voicu.
    AFK kanál je kanál jako každý jiný (backend porovnává jen, kdo byl
    ve stejném kanálu jako autor klipu).

    ID posíláme jako řetězce, protože Discord ID jsou větší, než co
    JavaScript umí v čísle přesně uložit (stejně to dělá i zbytek API).
    """
    users = []
    for channel in guild.voice_channels + guild.stage_channels:
        for member in channel.members:
            # Ostatní boti (hudební apod.) nás nezajímají.
            if member.bot:
                continue

            users.append({
                "discord_uid": str(member.id),
                "channel_id": str(channel.id),
                "muted": is_muted(member.voice),
                "deafened": is_deafened(member.voice),
                "games": current_games(member),
            })

    # Čas reportu si doplní backend sám (při uložení), proto ho neposíláme.
    return {"users": users}


def build_members_payload(guild: discord.Guild) -> dict:
    """Sestaví JSON pro /bot/members: všichni členové serveru (bez botů).

    Backend si podle toho přepíše tabulku `discord_members` – posíláme
    vždy celý seznam, ne jen změny, aby se nemohl rozejít.
    """
    members = []
    for member in guild.members:
        if member.bot:
            continue
        members.append({
            "discord_uid": str(member.id),
            "username": member.name,
            # display_name = přezdívka na serveru, jinak globální jméno, jinak username.
            "nickname": member.display_name,
            # display_avatar = profilovka na serveru, jinak vlastní, jinak výchozí.
            "avatar_url": member.display_avatar.replace(size=128, static_format="png").url,
        })
    return {"members": members}


# ==============================================================================
# Čitelné chyby z backendu
# ==============================================================================
# Backend je za Cloudflare Tunnelem. Když backend nebo `cloudflared` neběží,
# neodpoví backend, ale Cloudflare: kódem 5xx a celou HTML stránkou.
# Tu do logu nechceme, jen krátké vysvětlení.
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
    """Krátký popis chybné odpovědi pro log (bez HTML stránek)."""
    known = CLOUDFLARE_ERRORS.get(response.status)
    if known:
        return known

    # Backend vrací chyby jako JSON {"error": "..."}.
    if response.content_type == "application/json":
        try:
            data = await response.json()
            if isinstance(data, dict) and "error" in data:
                return f"{response.status}: {data['error']}"
        except (aiohttp.ContentTypeError, ValueError):
            pass

    # Cokoliv jiného (HTML, prázdná odpověď): jen kód a jeho název.
    return f"{response.status} {response.reason or ''}".strip()


# ==============================================================================
# Odesílání na backend s limitem 15 s
# ==============================================================================
class ThrottledSender:
    """Posílá jeden druh dat (reporty, nebo seznam členů) nejvýš jednou za 15 s.

    `path` je cesta na backendu, `build` funkce, která z serveru sestaví JSON.
    Bot má dva takové odesílače, každý s vlastním limitem, aby změna členů
    nezdržela report o voicu a naopak.
    """

    def __init__(self, client: discord.Client, path: str, build):
        self.client = client
        self.path = path
        self.build = build
        self.session: aiohttp.ClientSession | None = None

        # Čas posledního odeslání (time.monotonic(), ne hodiny systému,
        # aby to nerozbila změna času).
        self.last_sent: float = 0.0

        # Naplánované odeslání, které ještě čeká (nebo None).
        self.pending: asyncio.Task | None = None

    def something_changed(self):
        """Zavolej, kdykoliv se něco změní. Sám rozhodne, kdy poslat."""
        # Už čeká naplánované odeslání? To si stav přečte až při odeslání,
        # takže tuhle změnu pobere taky. Není co dělat.
        if self.pending is not None:
            return

        elapsed = time.monotonic() - self.last_sent
        wait = max(0, config.REPORT_INTERVAL_SECONDS - elapsed)

        self.pending = asyncio.create_task(self._send_later(wait))

    async def _send_later(self, wait: float):
        try:
            # Opakujeme, dokud se odeslání nepovede. `pending` je celou dobu
            # nastavené, takže změny mezitím nic dalšího neplánují: každý
            # pokus si stav serveru přečte znovu a pobere je.
            failures = 0
            while True:
                if wait > 0:
                    log.debug("%s za %.1f s", self.path, wait)
                    await asyncio.sleep(wait)

                guild = self.client.get_guild(config.DISCORD_GUILD_ID)
                if guild is None:
                    return

                # Stav čteme až teď, těsně před odesláním.
                sent = await self._post(self.build(guild))
                self.last_sent = time.monotonic()
                if sent:
                    if failures:
                        log.info("Backend je zase dostupný (%s).", self.path)
                    return

                # Nepovedlo se: další pokus za 15 s, pak 30 s, 60 s…
                # nejvýš po intervalu pravidelné synchronizace.
                failures += 1
                wait = min(config.REPORT_INTERVAL_SECONDS * 2 ** (failures - 1), config.RESYNC_MINUTES * 60)
                log.info("%s zkusím znovu za %.0f s.", self.path, wait)
        finally:
            # Ať to dopadne jakkoliv, uvolníme místo pro další plánování.
            self.pending = None

    async def _post(self, payload: dict) -> bool:
        """Pošle JSON na backend. Vrátí True, když ho backend přijal."""
        url = f"{config.BACKEND_URL}{self.path}"
        try:
            # ssl=True: certifikát backendu se musí ověřit (jen v testovacím
            #   režimu povolíme self-signed).
            # allow_redirects=False: kdyby backend (nebo někdo podvržený) odpověděl
            #   přesměrováním jinam, bot tam klíč v hlavičce nepošle.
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
            # Backend neběží nebo neodpovídá (výpadek internetu, DNS…).
            log.warning("%s se nepodařilo odeslat: %s", self.path, error or type(error).__name__)
            return False


class Backend:
    """Spojení s backendem: jedno HTTP spojení a dva odesílače."""

    def __init__(self, client: discord.Client):
        self.session: aiohttp.ClientSession | None = None
        self.voice = ThrottledSender(client, "/bot/reportactivity", build_payload)
        self.members = ThrottledSender(client, "/bot/members", build_members_payload)

    async def start(self):
        """Otevře HTTP spojení. Volá se jednou při startu bota."""
        session = aiohttp.ClientSession(
            headers={
                "Authorization": f"Bearer {config.BOT_API_TOKEN}",
                # Vlastní User-Agent, ať je bot v logách (a v Cloudflare) poznat.
                "User-Agent": "ClipshareBot/1.0",
            },
            timeout=aiohttp.ClientTimeout(total=10),
        )
        self.voice.session = session
        self.members.session = session
        self.session = session

    async def get_stats(self) -> dict | None:
        """Statistiky z backendu (GET /bot/stats), např. {"clips": 248}.

        Volá se při příkazu /clipshare. Když backend neodpoví do 2 s,
        vrátí None a zpráva se pošle bez statistik.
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
