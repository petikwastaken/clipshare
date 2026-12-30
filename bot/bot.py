"""
Clipshare Discord bot.

What it does:
  1. Watches voice channels (join, leave, mute, deafen) and the games people
     in the channels play (only games, not Spotify etc.). On a change it sends
     the state of all voice channels to the backend (POST /bot/reportactivity).
  2. Sends the list of server members (POST /bot/members) on startup and on a change.
  3. Has the /clipshare command: what Clipshare is, number of clips (GET /bot/stats) and a link.
Both 1 and 2 are sent at most once per 15 s.

How to run (from the bot/ folder):
    pip install -r requirements.txt
    python bot.py

The design is described in detail in README.md.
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
# Intents = which events the bot asks Discord for
# ==============================================================================
# `members` and `presences` are so called privileged intents. You have to turn them on
# in the Developer Portal (Bot -> Privileged Gateway Intents), otherwise the bot won't connect.
#   - voice_states: who is in which channel and if they're deafened
#   - members:      list of server members (without it channel.members would be incomplete)
#   - presences:    what the person is playing (activities)
intents = discord.Intents.none()
intents.guilds = True
intents.voice_states = True
intents.members = True
intents.presences = True

GUILD = discord.Object(id=config.DISCORD_GUILD_ID)

# Image of the emoji that the bot uploads to its own application.
EMOJI_FILE = Path(__file__).with_name("clipshare.png")


class ClipshareBot(discord.Client):
    def __init__(self):
        super().__init__(intents=intents)
        # Tree of slash commands (/clipshare).
        self.tree = app_commands.CommandTree(self)
        self.backend = Backend(self)
        self.emoji = ""  # "<:clipshare:ID> ", filled in by load_emoji()

    async def load_emoji(self):
        """Only the application's own bot can use its emoji, so every instance
        has a different ID. It's found by name, and when it's missing the bot uploads it."""
        try:
            emojis = await self.fetch_application_emojis()
            emoji = next((e for e in emojis if e.name == "clipshare"), None)
            if emoji is None:
                emoji = await self.create_application_emoji(name="clipshare", image=EMOJI_FILE.read_bytes())
            self.emoji = f"{emoji} "
        except (discord.HTTPException, OSError) as error:
            log.warning("Emoji clipshare se nepodařilo připravit, zprávy budou bez něj: %s", error)

    async def setup_hook(self):
        """Runs once after login, before on_ready."""
        await self.backend.start()
        await self.load_emoji()

        # Registers the commands on our server. Doing it on every start is fine,
        # Discord compares the changes by itself.
        self.tree.copy_global_to(guild=GUILD)
        try:
            await self.tree.sync(guild=GUILD)
        except discord.Forbidden:
            # 50001 Missing Access: the bot isn't on the server, it was invited without the
            # `applications.commands` scope, or DISCORD_GUILD_ID is wrong.
            # Reports work even without the command, so the bot keeps running.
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
# Regular sync
# ==============================================================================
# Reports on changes can get lost sometimes (the backend restarts, the internet
# goes down). That's why the bot sends the state again every few minutes, even when
# nothing changed. It also tells the backend that the bot is alive: when no report
# comes for longer than ~2x this interval, the bot probably isn't running.
@tasks.loop(minutes=config.RESYNC_MINUTES)
async def resync_loop():
    bot.backend.voice.something_changed()


# ==============================================================================
# Events
# ==============================================================================
@bot.event
async def on_ready():
    """After (re)connecting to Discord we send the current state and the member list.

    The bot could have been turned off or disconnected, so the backend can have an old state.
    on_ready is also called after a connection dropout, so this puts everything back in sync.
    """
    log.info("Přihlášen jako %s", bot.user)

    # In case someone added the bot to a foreign server while it was turned off.
    for other in bot.guilds:
        if not is_our_guild(other):
            log.warning("Jsem na cizím serveru %s (%s), odcházím.", other.name, other.id)
            await other.leave()

    if bot.get_guild(config.DISCORD_GUILD_ID) is None:
        log.error("Bot není na serveru %s. Pozvi ho tam (viz README).", config.DISCORD_GUILD_ID)
        return

    # Members could have changed while the bot wasn't running.
    bot.backend.members.something_changed()

    # The loop runs for the first time right when it starts, so it sends the state itself.
    # On a repeated on_ready (after a dropout) it's already running, so we request the report by hand.
    if resync_loop.is_running():
        bot.backend.voice.something_changed()
    else:
        resync_loop.start()


@bot.event
async def on_guild_join(guild: discord.Guild):
    """Someone added the bot to a server. If it's not our server, we leave right away.

    One bot (and one backend) serves one server. On foreign servers
    it would just get their events for nothing.
    """
    if not is_our_guild(guild):
        log.warning("Přidán na cizí server %s (%s), odcházím.", guild.name, guild.id)
        await guild.leave()


@bot.event
async def on_voice_state_update(member: discord.Member, before: discord.VoiceState, after: discord.VoiceState):
    """Someone joined, left, moved or changed their deafen, mic or camera."""
    if member.bot or not is_our_guild(member.guild):
        return

    # Joined, left or moved to another channel.
    if before.channel != after.channel:
        bot.backend.voice.something_changed()
        return

    # Stayed in the same channel. We care about mic and deafen. Camera
    # and streaming trigger this event too, we ignore those.
    if is_muted(before) != is_muted(after) or is_deafened(before) != is_deafened(after):
        bot.backend.voice.something_changed()


@bot.event
async def on_presence_update(before: discord.Member, after: discord.Member):
    """The activity changed (game, Spotify, online/idle status...)."""
    if after.bot or not is_our_guild(after.guild):
        return

    # We don't care what people play outside a voice channel.
    if after.voice is None or after.voice.channel is None:
        return

    # This event also comes when the status or the Spotify song changes.
    # We only report when the game changed.
    if current_games(before) != current_games(after):
        bot.backend.voice.something_changed()


# Member changes: the backend keeps a copy of the list (for picking a person in the GUI and tag names).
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
    """Change on the server: nickname, server avatar (and roles, we ignore those)."""
    if after.bot or not is_our_guild(after.guild):
        return
    if before.display_name != after.display_name or before.display_avatar != after.display_avatar:
        bot.backend.members.something_changed()


@bot.event
async def on_user_update(before: discord.User, after: discord.User):
    """Account change: username, global name, avatar (applies on all servers)."""
    if after.bot:
        return
    if (before.name, before.display_name, before.display_avatar) != (after.name, after.display_name, after.display_avatar):
        bot.backend.members.something_changed()


# ==============================================================================
# The /clipshare command
# ==============================================================================
def clips_text(count: int) -> str:
    """Sentence with the number of clips in Czech: "je 1 klip", "jsou 3 klipy", "je 248 klipů"."""
    if count == 1:
        return "je **1 klip**"
    if 2 <= count <= 4:
        return f"jsou **{count} klipy**"
    return f"je **{count} klipů**"


@bot.tree.command(name="clipshare", description="Co je Clipshare a kde ho najdeš")
async def clipshare_command(interaction: discord.Interaction):
    """Message for server members: why Clipshare, what it can do, how many clips there are and a link."""
    # The number of clips is loaded from the backend. Discord wants a response within 3 s,
    # so first "Bot is thinking..." and we send the message after that.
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
        color=discord.Color(0xF2EA00),  # yellow from the Clipshare brand
    )

    # Button with a link to the web (Discord opens it in the browser).
    view = discord.ui.View()
    view.add_item(discord.ui.Button(label="Otevřít Clipshare", url=config.CLIPSHARE_URL))

    await interaction.followup.send(embed=embed, view=view)

if __name__ == "__main__":
    # log_handler=None: we already set up logging above with basicConfig.
    bot.run(config.DISCORD_BOT_TOKEN, log_handler=None)
