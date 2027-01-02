# Co-op over the network: seats, bodies, holds, saves

On `NET.md`'s network. The break and the
ready check: `PARTY.md`; the party's fall: `FALLING.md`.

## Seats and bodies
- `kjk host` holds 3 seats (`--seats`; one more is refused "the host's 3
  seats are all taken"). On a module the guests play the party's
  companions (`--guests companions`); on the course, the duel floor and
  the ring a player each, and 2 seats unless told (every seat's player
  stands from the start, so a third would stand idle).
- Each authority step (`world::drivers::assign`, first) a guest that sent a
  command takes the first party member no one drives (joining order, the
  standing first); none free, it flies a remote droid (below). One that
  leaves the party or dies frees its guest. A guest whose
  connection ends leaves its companion to its AI, kept for it 60 s
  (`KEEP_MS`, `Snapshot::kept`): no other seat takes it, back it takes it
  first, planning counts it meanwhile.
- A guest can take any companion no player controls, at any time outside
  a conversation, a pazaak match or a store. A party conversation, one that
  holds every player, refuses every take, and so does a pazaak match the
  guest's companion watches. The guest clicks the
  companion's portrait or presses the leader key, and its game sends
  `Action::Play`. The guest's HUD lists the whole party for this, its own
  body first (`cast::bar_of`). The host writes the choice to `Kept`, so in
  that step the guest drives the companion and the one it left goes back
  to its AI. A companion kept for a guest who is away counts as free,
  because its AI plays it. Two guests who ask for one companion in a step
  are decided in seat order. A guest whose companion is down keeps it
  until the guest takes another. A guest flying a droid can take a
  companion too, and its HUD then lists the whole party as the first seat
  sees it. The host's machine uses the same action when a guest
  plays the main character. The main character is never free in play.
  Probes `take_free_companion` to `set_leader_before_a_take`, and the
  `leader key` group of `kjk sim probes`.
- No seat takes a character another seat plays. The first seat's leader
  switch (`Action::Lead`, `Action::SetLeader`) onto a guest's companion is
  refused, and so is a guest's take of it. The first seat's leader switch
  onto a free companion comes before a guest's take of it in the same
  step. A portrait of a character another player plays shows that
  player's number ("P2").
- The companion stays a creature (`Kind::Object`): its mind's `driver`
  names the seat and the world derives `Avatar(seat)`, so moving, Use,
  containers, locks and exits are its seat's. A story's script or a
  conversation still moves it (`Mind::steered`, predicted as a creature),
  and it pushes idle bystanders aside on KOTOR's walker as an undriven
  companion does: only the party's leader pushes no one (Hendar's gate,
  probe `guest_companion_pushes_in_scenes`);
  its own AI hooks do not (`Engine::own_ai_on_driven`), nor the code they
  defer, assign or queue for it (`Delayed::ai`: K1's `k_ai_master` attacks
  through it, which took a guest's companion off its player whenever
  another party member was hit, probe `own_ai_skipped_when_driven`). Its
  dialogue hook answering a line it heard is its own AI too: K1's
  companions answer the party's combat shouts ("GEN_I_WAS_ATTACKED")
  with an attack, which took a guest's companion out of its player's
  hands for the rest of a round. One PC to scripts.
- What a guest's companion does itself is done by the character its
  player controls, KOTOR's party leader: a script its act raises (a door
  it opens or fails to open, a lock it picks, a thing it uses) sees it
  lead the party (`Pending::leads`; `GetPartyMemberByIndex(0)`,
  `GetIsPC`), the party's leader unchanged after. The Endar Spire's first
  door opens for Trask leading (`k_pend_door01`), so for the guest
  playing Trask too, not only for the host's portrait click.
- Every seat's acting body is on the players' side of a conversation a
  script queues (`dialogue::converse`): a console whose `OnUsed` talks to
  `GetLastUsedBy()` with no DLG named (the Endar Spire's
  `k_pend_comp07`) talks with its own DLG to the guest's companion that
  used it, not with the companion's DLG.
- The first seat drives a creature the same way while a script has
  switched it to one (`SwitchPlayerCharacter`, `world::switch`), its own
  character benched; that creature is the PC then, and a guest driving
  it gives it up (`docs/WORLD-STATE.md`).
- A companion leading the party (`SetPartyLeader`, the portrait click:
  `world::lent`) is the first seat's body while its own character stands;
  the snapshot names it (`Snapshot::leading`, KJKS 36), as clients and
  the host's own screens have no party table.
- Clients find their body with `Snapshot::body(seat)` (taken, lent or
  lost: drawn where the host has it; the target block, the camera and the
  use key go by it); its own figure only while it has one.

## Several players on one machine

Splitscreen is under construction (the plan is
`docs/superpowers/plans/2027-01-01-native-splitscreen.md`). The session
already takes several players from one machine. Each has a client of its own,
joined to the machine's server through memory in place of the network
(`net::io::Loopback`, `game::solo::Solo::add_player`). The first is the
host's player in seat 0. Each of the others takes the seat of their place,
plays a companion as a guest over the network does, and can leave and come
back (`Solo::remove_player`). Conversations follow the rules for players who
share one screen (`DIALOGUE.md`, "One screen").

`kjk play --split SCRIPT` adds such a player, and is given once for each
further player, three at most. The script moves the player as `--moves` moves
the first.

Each player has a view of the world in their own part of the window
(`game::split_views`, `game::play_view::further`). Two players are one above
the other, or side by side with the setting `display.split_side_by_side`.
Three have the top half and the two quarters below it. With the setting
`display.split_three_equal` they have a quarter each, and the third quarter is
at the bottom in the middle. Four players have a quarter each. The world is simulated once and its characters are posed once for all the views.
A conversation, a movie, a script's fade, photo mode and a loading screen use
the whole window. Each player's HUD and menus are in their own part, and a
menu of one player does not stop the others (`game::ui_view::further`). With the setting
`display.split_menus_whole`, an open menu of any player fills the whole window
and holds the game for everybody until it closes. Only the first player saves, loads and quits the
game.

What one player does changes nothing for the others. Each player has their own
lock-on, aim assist, camera orbit and zoom, low ready, pistol grip, vibration,
power wheel and open screens (`game::player_screens`). "State of its own for
each player" below says how a feature is written for that.

Each player has personal settings (`settings::personal`): the bindings and how
the controls feel, the camera, aim assist, the reticles, the HUD, and the
effects on their view. The settings file keeps those of the second player with
`p2.` before the name. They start as a copy of the first player's. Graphics,
sound volume and the rules of the game are the same for everybody. Each player
chooses first or third person for their own view.

Each player has a colour, which goes by their number (`UiTokens::player`). Each
game has four, which go with its own palette. In KOTOR 1 they are blue, mint
green, light steel and lavender. In KOTOR 2 they are jade, light blue, pale
gold and lavender. The minimap and the map page show an arrow in that colour
for each player, and a companion's portrait shows the number of the player who
plays it in that colour (`game::map_view`). "Partner arrow" in the Reticle
Settings is off by default. With it on, that player's view also shows where the
other players are (`game::partner_view`). An arrow at the side points to one
who is off the screen, with their number and how far away they are. One who is
on the screen has their number over their head.

A conversation fills the whole window, and so does a computer's screen with its
camera pictures. The player whose character it listens to answers, skips and
leaves with their own controller or keyboard (`game::split_talk`). What the
other players press picks nothing.

With the setting `display.split_terminals_whole` off, a computer's screen and
its camera pictures stay in its user's part of the window, and the other
players play on. The simulation decides this when a player starts to use the
computer (`OneScreen::Conversations`), so a change of the setting applies from
the next computer. The rooms around every player's camera are shown, and those
that a camera picture films too (`scene::show_further_rooms`).

`kjk play --split pad` adds a player with a controller of their own
(`game::split_input`). With one controller connected, the second player has it
and the first plays with the keyboard and the mouse. With two, each player has
one. The first player's game does not see the other player's controller at
all, so no menu, conversation or action of one player can hear the other. The
Assign Controllers page can give each controller, and the keyboard with the
mouse, to any player (`split_input`). The keyboard stays with the first player while
that player has no controller, so that the menus can always be used. A player
whose controller is unplugged gets it back when it is connected again. The game
waits until then.

### State of its own for each player

This is a rule for every feature that is here now and for every new one. If a
feature remembers something that one player did, chose or sees, each player on
the machine has their own copy of it. Lock-on is an example. When the first
player locks on to an enemy, only the first player's camera turns to it.

To decide where a value belongs, ask whether two players could need different
values at the same moment.

| The value is | Examples | Where it goes |
|---|---|---|
| One player's | The locked target, an open menu, the camera's zoom, a held button, a timer that a button started | A resource named with `own_resource` |
| One player's choice in the menus | Aim assist, the reticles, the bindings | A setting that `settings::personal` names, read with `own_settings` or `Settings::of_player` |
| The same for everybody | The world, the graphics settings, the sound volume, a cutscene | An ordinary resource |

A feature for one player is added in these steps.

1. Keep its state in a resource. Do not keep it in a `static` or in a field of
   a resource that all players use. Where a `static` cannot be avoided, make it
   an array of `split_views::MOST_PLAYERS` values and pass the player's number.
2. Call `init_resource` and then `own_resource` for that resource in the plugin.
   A resource that the game itself does not have is not given to the other
   players either, and a system that reads it then finds nothing. Each further player then
   has their own, and it is in place of the first player's while that player's
   systems run.
3. Add the systems for the first player as usual. Add the same systems for the
   other players with `further_systems`, in the phase `Input`, `Screens` or
   `View`. A `Local` in such a system is already each player's own.
4. Read the player's seat from `OwnSeat` and the player's buttons from
   `Actions`. Do not assume seat 0, and do not read a controller or the keyboard
   directly. Take the player's camera from `OwnCamera`.
5. If something happens for the whole machine, such as pausing the game or
   limiting the frame rate, decide what it does while only one player asks for
   it, and write that down. An open menu of one player, for example, does not
   limit the frame rate for the others.
6. Add a probe in which each player uses the feature in turn while the others do
   nothing. It fails if anything changes for another player.
   `lock_on_each_player_alone`, `split_own_view` and `split_own_menu` are
   examples.

The console reaches a further player's screens with `ui player 2 open
inventory`, which helps to check a screen by eye.

## The remote droid
Design: `docs/superpowers/specs/2026-10-29-remote-droid-design.md`; its
numbers: `data/rules/remote.toml` (`kjk rules`).
- The party's size alone decides who flies one: a guest with no party
  member free flies only while the party has fewer characters than
  players (the host's own and each companion in the party table, down or
  standing). With one for every player no guest ever flies: a guest whose
  companion is down keeps it and waits for the revive, and one left
  bodiless while a companion leads watches the party. Phantom seats fly
  regardless (probes `no_droid_while_companion_leads`, `…_down`).
- It is TSL's remote (Bao-Dur's,
  `Droid_SensorBall`): launched from the body it let go, else behind the
  leader; docked the step a companion frees up (`world::remote::launch`,
  after `drivers::assign` and `scene::hold`). Not an entity: a world
  resource and `Snapshot::remotes`, made again each step, never saved.
- It hovers 1 to 3 m over its floor, under a ceiling, through nothing a
  player can't pass, sliding along walls; leashed 20 m to the nearest
  standing member; Use, falling out or getting stuck put it behind the
  leader (`remote::flight`). Nothing sees, blocks, targets or hurts it; it
  opens, uses, talks to and trips nothing (probe `changes_nothing_else`).
- Its kit (`remote::kit`, authority, no dice): attack the shock bolt (3 HP
  on the first body along the view), alternate attack the Sonic Blast (a
  6 m, 60° cone thrown back as a half-strength push, medium or smaller
  knocked down), action bar slot 1's key the stim dart (the member under the
  crosshair, else the nearest downed, else hurt: up with 25% or +10%).
- One gate (`remote::gate`): bolt and blast touch only a creature hostile
  to the leader, alive and keeping the party in combat, that no script
  protects (Min1HP, plot, immortal, in a conversation); the dart holds off
  a member fighting a protected one (a duel) and once the party is lost.
  Hits are credited to seat 0's acting body: XP, `GetLastAttacker`.
- While a conversation holds the world or a fade covers the screen it is
  hidden, still and its kit off; a guest who first speaks then gets none
  till it ends. A movie or a break holds the session itself.
- The chaos chain (`kjk chain k1 --droids chaos`) is a check run when
  the droid changes, not a gate: two phantom guests fly droids at random
  and press their whole kit, each route from the plain chain's own
  checkpoint (droids end fights sooner, and the routes are walked against
  one timeline). It passes when every route is met with its droids flying;
  what the story does differently goes to `story-changes.txt` for a look:
  dice and timing (random lines, swoop times) and fights won sooner
  (Hendar saved at the Undercity gate) are expected.
- The co-op chain (`kjk chain <game> --coop` and `kjk playthrough <game>
  <module> <route> --coop`, with `--coop-netem`, default
  `delay=50ms,jitter=5ms,loss=2%,burst=3`): Seat 0 (host) and Seat 1
  (guest driving a companion when present, or a remote droid when
  alone) take turns across goals over virtual-time `SimNet`, keeping
  checkpoints isolated in `kjk-artifacts/checkpoints/<game>-coop/` (so
  solo checkpoints stay untouched), and auditing every tick's rebuilt
  snapshot hash (`wrong == 0`), guest liveness (`guest_ended == null`),
  and save-copy delivery (`save_copies_received == save_copies_sent`).
- The client: its model turned to its seat's view, yaw and pitch, and its
  kit drawn with KOTOR's own (`remote_view`: the ion blaster's bolt to
  where the shock bolt stopped, `Remote::bolt_to`; the sonic grenade's
  blast; the medpac's heal on the dart's patient). The camera follows the
  own droid from its predictions (`cast::remote_in`, `play_view::OwnRemote`),
  as it does the own body; KOTOR's HUD shows its three buttons with the
  grenades' and medpac's icons, the seconds left, the name of the one last
  fired, and "No one hurt" for a dart with no one to treat.

## The lobby
The menu's Host opens the co-op lobby after the host picks a save or makes
a new character (`game::lobby_host`, the screen `ui::screens::lobby`). The
world is not loaded yet. Guests join it as they would join a game: the
handshake and the data check are the same, and a guest on another build is
refused as before. After the handshake a guest gets the lobby's state
instead of a welcome (`net::session::lobby`, messages 16 to 20).

- The host plays the save's main character when the lobby opens. Each
  guest is given the first free companion, the party's own first, and can
  choose another. A guest who chooses a companion another player plays
  swaps characters with that player. A guest with no companion left flies a
  remote droid.
- One rule says which companions can be chosen
  (`sim::script::party_choice`), the same one the in-game party selection
  screen uses. A companion the story has taken away cannot be chosen.
- The host chooses the saber rules, the collision and "Show chosen
  replies", and fills the companion places no guest took. The game
  controls those companions. With "Show chosen replies" on (the default),
  the reply a player takes is shown to every player in the conversation
  before it runs (`DIALOGUE.md`, "The chosen reply").
- The host chooses who can use cheat console commands on the **Cheats**
  row (`game.cheats`: `off`, `host` [default], or `all`; see `CONSOLE.md`).
  The simulation enforces this rule on every cheat order. Under any rule,
  players can only edit their own character and unclaimed companions, and
  `warp` and `load` are always host-only.
- Start writes the lobby's party into the save as the party changes the
  games' own scripts make (`Save::queue_party`), seeds each guest's seat
  with its companion (`Save::seat_companions`, through `Kept`), and plans
  the save's module for the players present: the host and each guest who
  plays a companion (`Save::plan_for`). The world then loads with three
  seats, and the guests are welcomed into it on the connections they
  joined the lobby with (`Server::begin`).
- The story's own scripts still run after Start. A save made as a module
  starts can have an arrival script that changes the party. Dantooine's
  first arrival (`k_pdan_trig1301`) takes Bastila and Carth out of the
  party for the Jedi Council's scene, whatever the lobby chose. The guest
  who chose such a companion then has none to drive until the story gives
  one back.
- The command line's `kjk host`, `cargo xtask duo` and the chain open no
  lobby. `kjk host --load ID --lobby N` opens one with no player and
  starts once N guests are Ready (`kjk join --lobby-script
  ready|swap|hero`).

### The main character's player
Any player can play the main character
(`docs/superpowers/specs/2026-11-16-guest-main-character-design.md`).

- The main character is the first portrait in the lobby's Companions row,
  labelled with the name of its player. A player who chooses it swaps
  characters with the player who has it, and gets nothing else: the main
  character always has exactly one player (`session::lobby::Lobby`). A
  player who swaps it away gets what the other player had, a companion or
  a remote droid. When its player leaves the lobby, the host plays it
  again.
- In a part of the story where a companion plays the story's character,
  the lobby shows that companion in the main character's place, with its
  own name, portrait, class and level. That is the companion a script
  switched the first seat to (`Party::switched`: KOTOR 2's T3-M4 in the
  prologue and in Vogga's warehouse, Atton on Goto's yacht, Visas Marr on
  Dxun, the remote on Malachor, and KOTOR's HK-47 on the Leviathan), or
  the companion leading the party while the main character cannot be
  played (`lobby_host::main_playable`: away from the party or held by a
  script). Only the section's own party can then be chosen. A companion who
  leads there stays in the party.
- A companion the player chose to lead with the leader key, while the main
  character stands in the party, is an ordinary companion: the lobby shows
  the main character and offers the leader, and Start makes the main
  character lead again, as the game's own leader change does.
- At Start the slot that plays the main character sits in the first seat
  and the other slots in the seats after it, in slot order
  (`Lobby::seats`). The session's server seats each lobby player there
  (`Server::begin`), the host's own player too. The simulation's first
  seat is unchanged: its player leads the party, answers the story's
  dialogue, opens the galaxy map, forces a ready check and equips the
  companions nobody plays.
- The host's machine runs the world from whatever seat its player has. It
  saves, autosaves, loads and reloads after the party falls, and its lost
  box offers Load. Its in-game Load loads one of its own saves in place
  for every player, as the reload after a fall does. A guest's Load is
  greyed. Its own controls are read from its own seat
  (`sim_host::Authority::seat`, the `OwnSeat` the screens read).
- The seats last the whole session: a module change and the reload after
  the party fell keep them. A save keeps no seats. Loaded alone or hosted
  again, the host plays the main character.
- When the main character's player leaves on purpose, the host's player
  takes the first seat at once. When their connection is lost, the seat is
  kept for them for 60 seconds after the host times them out
  (`RECONNECT_US`); back within that time, they sit in it again. Then the
  host's player takes it (`Server::host_takes_first_seat`), and the game's
  mind plays the companion the host drove. The move changes only which
  connection's commands fill the first seat, so every machine sees it on
  the same step. A player who comes back later joins as a late guest.
  Meanwhile the first seat sends nothing: the main character stands still
  and its conversation waits. The host's first command in the seat
  answers nothing; its next answer counts once.

## Over the link
- A module is planned for the players driving a body then
  (`ModuleData::players`, in its digest). A player joining one, at once or
  late, plans it for the announcement's count (`session::Request::of`),
  as for each install after; else it is refused ("this machine builds
  another world than the host: …").
- A join compares the game's tables, modules and overrides
  (`vfs::fingerprint::world_group`). It does not compare `dialog.tlk` or
  the voice files (`streamwaves`, `streamvoice`). Each module's
  announcement compares the lines of game text its scripts may read and
  the lengths of its conversations' voiced lines instead
  (`sim::script::LibraryDigests`). A guest whose copy differs is refused at
  the first module that reads a differing line, and is told which of the
  two differs (`Mismatch::Text`, `Mismatch::Voices`). Each side's log has
  the digests it built ("installed" on the host, "built the host's level"
  on the guest).
- Save copies: message 13 in 64 KiB parts, one only when the
  reliable window is idle; kept by (host id, slot), 10 a host. Holds (movies, breaks): message 14 `Hold`
  carries the held snapshot and stops the players' prediction (each
  forgets what it predicted past it; the host drops the seats' commands,
  as for an install); `Resume` restarts their clocks; keepalives go on.
  A guest reads its input as the host does (`sim_host::PlayerInput`): none
  while a movie is up, and what the skip took is up until let go.
- A reload is an install no client can make: each says its state
  differs and is sent the host's whole at once.
- A seat's command missing past 16 ticks is its idle command
  (`Command::idle`: its last view and selections, nothing pressed), also
  through a hold and an install; none before its first command or after
  its connection ends. The host's own player is in the same process
  (`Link::set_in_process`): neither side times the other out.

## Commands
```bash
kjk net session --only save_copy|hold|reload   # each in virtual time
cargo xtask lobby --saves DIR --load k1-08 --droid k1-02   # the lobby: a host and two guests, a swap, and a guest who flies a droid
cargo xtask duo --stage end_m01aa --arrive entry --guests companions --follow end_trask   # the guest drives Trask
cargo xtask duo --preset exit   # the ready check at end_m01ab's exit, the install went
cargo xtask duo --preset remote   # end_m01ab, the guest flying a remote droid, its kit pressed
kjk sim probes --only remote   # the droid: launch, flight, gate, kit, holds, inert
kjk remote census k1   # every scripted round's module read for a protection the gate honours
kjk chain k1 --droids chaos   # after a plain `kjk chain k1`: each route alone from its checkpoint, two chaos droids; story changes listed in story-changes.txt
kjk chain k1 --coop           # 2-seat co-op chain (Seat 0 host + Seat 1 guest taking turns over simulated latency/loss)
kjk chain tsl --coop          # TSL 2-seat co-op chain with isolated checkpoints in kjk-artifacts/checkpoints/tsl-coop/
cargo xtask duo --preset race   # the swoop race in co-op, a run per seat (MINIGAMES.md); --preset turret: the Ebon Hawk's guns
```
