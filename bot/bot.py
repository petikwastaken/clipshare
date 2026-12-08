"""
Clipshare Discord bot.

Co dělá:
  1. Sleduje hlasové kanály (připojení, odpojení, ztlumení, ohlušení) a hry,
     které lidé v kanálech hrají (jen hry, ne Spotify apod.). Při změně pošle
     stav všech hlasových kanálů na backend (POST /bot/reportactivity).
  2. Posílá seznam členů serveru (POST /bot/members) při startu a při změně.
  3. Má příkaz /clipshare: co je Clipshare, počet klipů (GET /bot/stats) a odkaz.
Obojí odesílá nejvýš jednou za 15 s.

Spuštění (ze složky bot/):
    pip install -r requirements.txt
    python bot.py

Podrobný popis návrhu je v README.md.
"""

import logging
from pathlib import Path

import discord
from discord import app_commands
from discord.ext import tasks

import config
from reporter import Backend, current_games, is_deafened, is_muted

logging.basicConfig(level=logging.INFO, format="%(asctime)s %(levelname)s %(name)s: %(message)s")
log = logging.getLogger("clipshare.bot")

# ==============================================================================
# Intenty = o jaké události si bot u Discordu řekne
# ==============================================================================
# `members` a `presences` jsou tzv. privilegované intenty. Musíš je zapnout
# v Developer Portalu (Bot → Privileged Gateway Intents), jinak se bot nepřipojí.
#   - voice_states: kdo je v kterém kanálu a jestli má deafen
#   - members:      seznam členů serveru (bez něj by channel.members byl neúplný)
#   - presences:    co člověk hraje (activities)
intents = discord.Intents.none()
intents.guilds = True
intents.voice_states = True
intents.members = True
intents.presences = True

GUILD = discord.Object(id=config.DISCORD_GUILD_ID)

# Obrázek emoji, které si bot sám nahraje do své aplikace.
EMOJI_FILE = Path(__file__).with_name("clipshare.png")


class ClipshareBot(discord.Client):
    def __init__(self):
        super().__init__(intents=intents)
        # Strom slash příkazů (/clipshare).
        self.tree = app_commands.CommandTree(self)
        self.backend = Backend(self)
        self.emoji = ""  # "<:clipshare:ID> ", doplní load_emoji()

    async def load_emoji(self):
        """Emoji aplikace může použít jen její vlastní bot, takže ID má každá
        instance jiné. Najde se podle jména, a když chybí, bot ho nahraje."""
        try:
            emojis = await self.fetch_application_emojis()
            emoji = next((e for e in emojis if e.name == "clipshare"), None)
            if emoji is None:
                emoji = await self.create_application_emoji(name="clipshare", image=EMOJI_FILE.read_bytes())
            self.emoji = f"{emoji} "
        except (discord.HTTPException, OSError) as error:
            log.warning("Emoji clipshare se nepodařilo připravit, zprávy budou bez něj: %s", error)

    async def setup_hook(self):
        """Proběhne jednou po přihlášení, ještě před on_ready."""
        await self.backend.start()
        await self.load_emoji()

        # Zaregistruje příkazy na náš server. Stačí při každém startu,
        # Discord si změny sám porovná.
        self.tree.copy_global_to(guild=GUILD)
        try:
            await self.tree.sync(guild=GUILD)
        except discord.Forbidden:
            # 50001 Missing Access: bot na serveru není, byl pozván bez scope
            # `applications.commands`, nebo je špatně DISCORD_GUILD_ID.
            # Reporty fungují i bez příkazu, proto bot poběží dál.
            log.error(
                "Příkaz /clipshare se nepodařilo zaregistrovat na server %s (Missing Access). "
                "Zkontroluj DISCORD_GUILD_ID a pozvi bota znovu se scope "
                "`bot` + `applications.commands` (viz README, Nastavení v Discordu).",
                config.DISCORD_GUILD_ID,
            )

    async def close(self):
        await self.backend.close()
        await super().close()


bot = ClipshareBot()


def is_our_guild(guild: discord.Guild | None) -> bool:
    return guild is not None and guild.id == config.DISCORD_GUILD_ID


# ==============================================================================
# Pravidelná synchronizace
# ==============================================================================
# Reporty při změnách můžou občas vypadnout (backend se restartuje, výpadek
# internetu). Proto bot jednou za pár minut pošle stav znovu, i když se nic
# nezměnilo. Backend podle toho zároveň pozná, že bot žije: když nepřijde
# report déle než ~2× tenhle interval, bot nejspíš neběží.
@tasks.loop(minutes=config.RESYNC_MINUTES)
async def resync_loop():
    bot.backend.voice.something_changed()


# ==============================================================================
# Události
# ==============================================================================
@bot.event
async def on_ready():
    """Po (znovu)připojení k Discordu pošleme aktuální stav a seznam členů.

    Bot mohl být vypnutý nebo odpojený a backend tak může mít starý stav.
    on_ready se volá i po výpadku spojení, takže se tím vše srovná.
    """
    log.info("Přihlášen jako %s", bot.user)

    # Kdyby bota někdo přidal na cizí server, zatímco byl vypnutý.
    for other in bot.guilds:
        if not is_our_guild(other):
            log.warning("Jsem na cizím serveru %s (%s), odcházím.", other.name, other.id)
            await other.leave()

    if bot.get_guild(config.DISCORD_GUILD_ID) is None:
        log.error("Bot není na serveru %s. Pozvi ho tam (viz README).", config.DISCORD_GUILD_ID)
        return

    # Členové se mohli změnit, zatímco bot neběžel.
    bot.backend.members.something_changed()

    # Smyčka hned při spuštění proběhne poprvé, takže stav pošle sama.
    # Při opakovaném on_ready (po výpadku) už běží, tak report vyžádáme ručně.
    if resync_loop.is_running():
        bot.backend.voice.something_changed()
    else:
        resync_loop.start()


@bot.event
async def on_guild_join(guild: discord.Guild):
    """Někdo přidal bota na server. Pokud to není náš server, hned odejdeme.

    Jeden bot (a jeden backend) slouží jednomu serveru. Na cizích serverech
    by jen zbytečně dostával jejich události.
    """
    if not is_our_guild(guild):
        log.warning("Přidán na cizí server %s (%s), odcházím.", guild.name, guild.id)
        await guild.leave()


@bot.event
async def on_voice_state_update(member: discord.Member, before: discord.VoiceState, after: discord.VoiceState):
    """Někdo se připojil, odpojil, přešel jinam nebo změnil ohlušení, mikrofon, kameru."""
    if member.bot or not is_our_guild(member.guild):
        return

    # Připojil se, odpojil nebo přešel do jiného kanálu.
    if before.channel != after.channel:
        bot.backend.voice.something_changed()
        return

    # Zůstal ve stejném kanálu. Zajímá nás mikrofon a ohlušení. Kamera
    # a streamování taky vyvolají tuhle událost, ty ignorujeme.
    if is_muted(before) != is_muted(after) or is_deafened(before) != is_deafened(after):
        bot.backend.voice.something_changed()


@bot.event
async def on_presence_update(before: discord.Member, after: discord.Member):
    """Změnila se aktivita (hra, Spotify, status online/idle…)."""
    if after.bot or not is_our_guild(after.guild):
        return

    # Mimo hlasový kanál nás hraní nezajímá.
    if after.voice is None or after.voice.channel is None:
        return

    # Tahle událost chodí i při změně statusu nebo písničky na Spotify.
    # Reportujeme, jen když se změnila hra.
    if current_games(before) != current_games(after):
        bot.backend.voice.something_changed()


# Změny členů: backend drží kopii seznamu (pro výběr člověka v GUI a jména tagů).
@bot.event
async def on_member_join(member: discord.Member):
    if not member.bot and is_our_guild(member.guild):
        bot.backend.members.something_changed()


@bot.event
async def on_member_remove(member: discord.Member):
    if not member.bot and is_our_guild(member.guild):
        bot.backend.members.something_changed()


@bot.event
async def on_member_update(before: discord.Member, after: discord.Member):
    """Změna na serveru: přezdívka, profilovka na serveru (a role – ty ignorujeme)."""
    if after.bot or not is_our_guild(after.guild):
        return
    if before.display_name != after.display_name or before.display_avatar != after.display_avatar:
        bot.backend.members.something_changed()


@bot.event
async def on_user_update(before: discord.User, after: discord.User):
    """Změna účtu: username, globální jméno, profilovka (platí na všech serverech)."""
    if after.bot:
        return
    if (before.name, before.display_name, before.display_avatar) != (after.name, after.display_name, after.display_avatar):
        bot.backend.members.something_changed()


# ==============================================================================
# Příkaz /clipshare
# ==============================================================================
def clips_text(count: int) -> str:
    """Věta o počtu klipů česky: „je 1 klip“, „jsou 3 klipy“, „je 248 klipů“."""
    if count == 1:
        return "je **1 klip**"
    if 2 <= count <= 4:
        return f"jsou **{count} klipy**"
    return f"je **{count} klipů**"


@bot.tree.command(name="clipshare", description="Co je Clipshare a kde ho najdeš")
async def clipshare_command(interaction: discord.Interaction):
    """Zpráva pro členy serveru: proč Clipshare, co umí, kolik je tam klipů a odkaz."""
    # Počet klipů se načítá z backendu. Discord chce odpověď do 3 s,
    # proto nejdřív „Bot přemýšlí…“ a zprávu pošleme až potom.
    await interaction.response.defer()
    stats = await bot.backend.get_stats()

    description = (
        "**Každý klip clutche, hlášky i failu pod jednou střechou.**\n"
        "Klipy v chatu zapadnou. Na Clipshare je najdeš i za rok "
        "podle hry, lidí nebo toho, co se stalo.\n\n"
        "Nahraj klip, nech ho otagovat (bot ví, kdo s tebou hrál a co) "
        "a pošli kamarádům odkaz."
    )
    if stats and isinstance(stats.get("clips"), int):
        description += f"\n\n{bot.emoji}Na Clipshare už {clips_text(stats['clips'])}."

    embed = discord.Embed(
        title="Clipshare",
        description=description,
        color=discord.Color(0xF2EA00),  # žlutá z brandu Clipshare
    )

    # Tlačítko s odkazem na web (Discord ho otevře v prohlížeči).
    view = discord.ui.View()
    view.add_item(discord.ui.Button(label="Otevřít Clipshare", url=config.CLIPSHARE_URL))

    await interaction.followup.send(embed=embed, view=view)

if __name__ == "__main__":
    # log_handler=None: logování už jsme nastavili výše přes basicConfig.
    bot.run(config.DISCORD_BOT_TOKEN, log_handler=None)
