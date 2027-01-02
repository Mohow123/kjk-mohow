# Native Splitscreen Plan

Status: proposed. Nothing here is built yet. This plan comes from reading the code. No build, bench or playtest was run for it.

This plan is written to work with the unmerged "Multi-PC co-op" change, upstream pull request 883. That change was read at commit `0fe4854` (2026-12-30). Check this plan against it again when it merges.

## Goal

Two players play one game on one computer, in one window. Player 1 has the top half of the screen and player 2 has the bottom half.

- Each player has their own camera, HUD and menus. One player's menu never covers, pauses or takes input from the other player's half.
- A conversation or a cutscene takes the whole screen. The screen splits again when it ends.
- One player at a time chooses the replies. Player 1 speaks in every important conversation. Player 2 speaks in the conversations they start, until a choice affects the story. There is no vote and no request card.

## Rules of play

1. Player 1 sits in seat 0 and plays the main character. Player 2 sits in seat 1 and plays their own character, or a companion. In a game without players' own characters, player 2 plays a companion, or flies the remote droid when no companion is free.
2. Opening a menu does not stop the world. The character of the player in the menu stands still and can be attacked. The Pause key still pauses the game for both players.
3. Both halves are split during play, including swoop races and turret sections. The whole screen is used for conversations, cutscenes, movies, loading screens, the main menu and the game over screen.
4. The chooser is the player who picks the replies:

| Conversation | Who chooses |
|---|---|
| A cutscene, or a scene the game starts, including one that player 2 walks into | Player 1, from start to finish |
| Player 1 talks to someone | Player 1 |
| Player 2 talks to someone | Player 2, until a set of replies includes a story reply. Player 1 then chooses for the rest of the conversation. |
| A player uses a computer terminal | That player, story replies included |
| One conversation leads straight into another | The chooser of the first one, unless a row above gives it to player 1 |

   A story reply is one that the game's existing check marks (`dialogue::story`). It can change a quest, a story flag, alignment, influence, the party, the area, who is hostile, items, credits or the main character. The handover happens before anyone picks from that set of replies. A reply that the game takes by itself, with nothing to choose, does not cause a handover.
5. Only the chooser's device picks replies, skips lines or leaves the conversation. The screen shows the chooser's name beside the replies.
6. If the chooser disconnects their gamepad, the game pauses and asks for it. If player 2 leaves the game, player 1 becomes the chooser.
7. A menu that is open when a conversation starts is hidden, and it comes back on the same page afterwards. A store or a container closes instead, because its stock can change during the conversation.
8. Short lines spoken over play (barks) do not take the whole screen.
9. A computer terminal takes the whole screen, as every conversation does. So do its security cameras and any cutscene that it starts. Only the player who used the terminal chooses its replies. A "Full-screen terminals" setting is on by default. With it off, a terminal and its security cameras stay in the half of the player who uses it, and the other player keeps playing. A cutscene that the terminal starts still takes the whole screen.
10. The character who started the conversation makes the skill checks, also after a handover. When player 2 started it, a Persuade reply uses the Persuade skill of player 2's character.

The first version is for two players on one computer. Phase 10 adds three and four players later. Phase 11 lets a splitscreen game be played together with online players, in this same pull request.

## What the code already has

- The simulation supports several seats, and companions, stores, pazaak, pauses and area changes know which seat they belong to.
- `solo.rs` already joins a local client to a local server in one process. `Server::in_process` already accepts a list of local peers.
- The host's own client predicts nothing, because the host steps the world in the same frame. A second local client can work the same way.
- In a hosted game, menus already leave the world running (`menu_holds_world` in `sim_host.rs`).
- `Snapshot::talk_for(seat)` already says which conversation a seat should see.

## Working with Multi-PC co-op

Pull request 883 lets up to four players bring their own characters. It changes things this plan depends on, so splitscreen is built on top of it and not beside it.

| What the pull request does | What splitscreen does with it |
|---|---|
| Each guest can create, save and keep their own character | Player 2 uses this. Splitscreen adds no second system for player characters. |
| A player is recognised by a secret id that the install keeps, and owns at most one character | Player 2 needs an id of their own, because both players share one install. See below. |
| A character's slot and a player's seat are different numbers | Splitscreen code finds a player's character through the seat, and never assumes that slot 1 is seat 1. |
| `Conversation::initiator` records who started a conversation, and that character makes the skill, feat, ability and Force power checks | Splitscreen keeps this for the checks. Who chooses is a separate matter, because player 1 can take over a conversation that player 2 started. |
| A guest still cannot take a story reply without the host | Splitscreen keeps the idea but hands the conversation to player 1 at once, with no request card. |
| The scripts still see one main character | Splitscreen keeps this. Quests and alignment changes work as they do in the pull request. |
| `SwitchPlayerCharacter` sections and minigames hide the guests' characters | In `SwitchPlayerCharacter` sections, player 2 plays a companion or the droid, as an online guest does. In a minigame, player 2 has their own swoop or their own gun. |
| The host seats players through orders that a recording replays | Player 2 joins and leaves through the same orders. |
| The HUD shows four to six portraits, and markers stand over the other players' characters | Each half must fit the wider party bar, and must draw the marker of the other player only. |
| Guests create characters, pick second classes and open the Your Character screen | These screens open in player 2's half. |

**Player 2's id.** The install's secret id belongs to player 1. Player 2's id is made from that secret and a label with the player's number, in the way the pull request already makes a separate id for a separate saves folder (`secret_of` in `co_pcs.rs`). Player 2 therefore gets the same character back each time on the same computer. A friend who made a character online from their own computer has a different id. In splitscreen they can borrow that character, but the save still lists it as the friend's.

**What can start before the pull request merges.** Phases 0, 3 and 4 do not need it, but Phase 4 edits some of the same files. Phases 1, 2, 6 and 8 need it. If it changes or is not merged, player 2 plays companions only, and Phase 2 must make sure that the skill checks stay with the starter.

Upstream's `main` also has code that lets co-op players stand in different areas, but no game mode turns it on. Splitscreen keeps both players in one area.

## What has to change

### Conversations need a new rule

Today's co-op rules do not match rule 4:

- When a guest picks a reply that moves the story, the guest's game asks the host to join (`Step::ask` in `script/dialogue/answers.rs`). Splitscreen must hand over without asking, and before the pick.
- Every player in a conversation may take the replies that do not move the story. The first answer wins.
- A conversation that a guest starts leaves the other player playing. That cannot work when the conversation fills the screen.

The splitscreen rule must live in the simulation, because replays and saves have to agree with it. Online co-op keeps its current rules.

### The client assumes one player

- `OwnSeat` and `Ui` are global resources, and each is read in 53 files of the game crate. The gamepad and keyboard `Actions`, the aim, the target and the lock-on are global too.
- `play_view::View` holds both the characters, which the players share, and the camera, which they do not. It has to be split.

### The renderer assumes one camera

About 20 places stop working with a second scene camera, and about as many use the first camera they find. These are the ones that need a design:

| System | Today | With two views |
|---|---|---|
| Room visibility (`cull_rooms`) | One list, from one camera | Show the rooms either camera needs, then cull for each view |
| Room occlusion queries | One camera's results | Off at first, then one set for each view |
| Lights (`pick_lights`) | At most 32, chosen for one camera | Choose for both cameras, then one list for each view if light is missing |
| Combat light tiles (`update_tiles`) | One screen grid | Off at first (the code already allows this), then one grid for each view |
| Shadow casters | At most 32, the nearest to one camera | Use the distance to the nearer of the two cameras |
| Particles | Built on the CPU to face one camera | Build camera-facing particles once for each view |
| FSR | One history for all cameras | Off in splitscreen |
| DLSS | One context for each camera | Off in splitscreen at first |
| Frame generation | One view | Off in splitscreen |

## Design decisions

### Each further player has a small world of their own

The first player's state stays in the global resources, where the game keeps it today. Each further player has a second, small Bevy `World` (`split_input::Further`). It reads that player's controller, and it is where that player's own state is kept between frames: their `Actions`, seat, target, `Ui` and so on.

The systems that fill in the HUD and step the menus run once for each further player, in the game's own world. While they run, that player's state has changed places with the first player's. The characters, the level, the snapshot and the assets are then simply there, and the systems hardly change. Each further player has schedules of their own, with their own copies of the systems, so that the `Local` state and the message readers of one player's systems are not another's. The menus and the HUD produce lists of things to draw (`DrawList`), and the game draws each player's lists into that player's part of the window.

The first version of this plan ran these systems inside each player's small world and lent the shared things to it. A survey of the code on 2027-01-02 showed that many of them look up characters in the game's world or add things to it, so they would all have to be rewritten.

The risk is a piece of state that is missing from the list of what changes places. The second player would then read or change the first player's. A probe checks for each piece of state on the list that the first player's is untouched after the second player's systems ran.

The camera is the one exception. `View` stays in the game's world and keeps a second set of camera state for each further player, which the same camera code moves (`play_view::further`).

Another way was considered, which turns the player state into components on a player entity. It means changing about 100 files that upstream changes every week, so every merge from upstream would conflict.

A game with one player has no second world and behaves as it does now.

### Nothing assumes two players

Phases 1 to 7 are built and tested for two players, but the code must work for any number from one to four.

- Seats, clients, devices, cameras, HUDs and menus are lists with one entry for each local player. No code has a "player 2" case.
- The layout is a list of areas of the window, one for each player. A player is known by the number of their area, not by "top" or "bottom".
- Each system in the renderer table takes a list of cameras, not a pair.
- The conversation rule is "the main character's player takes over from any other player". It does not name seat 1.

### Each view draws into its own image

Each player's camera draws into an off-screen image the size of that player's area. A last camera puts all the images and the menus on the window. Headless runs already draw the scene into an image.

The alternative was two cameras with viewports on the window. Some full-screen passes already respect a viewport, but not all of them have been checked. With separate images, each pass can keep treating its target as the whole screen. The cost is one extra copy for each frame.

A game with one player keeps today's path, with no extra copy.

### Conversations use one full-size camera

When a conversation takes the screen, all the players' views stop drawing and one full-size view starts. A conversation therefore costs the same as it does in single player.

## Phases

Each phase can be merged on its own and must leave single player and online co-op unchanged. The splitscreen option stays hidden until Phase 7 is done.

### Phase 0. Performance test

1. On a throwaway branch, draw the scene twice into two half-height images, with FSR, DLSS, frame generation and occlusion queries off.
2. Run `kjk bench` with the same scenes, settings and computer for one full view, for two half views and for four quarter views. The test needs two and four cameras, but no working players.
3. Record the frame time of all three, separately for the CPU and the GPU.
4. Check the menus and the HUD at the size of one half. Run the normal game in windowed mode and enter `ui set display.size 1920x540` in the console. Look at the inventory, the level-up screen, the store, the map and the HUD in a fight, from the distance of a couch. Repeat with `1280x400`, which is one half of a Steam Deck, and with `display.text_scale` raised. Write down each screen that is hard to read. This check needs no new code.

**Done when** the owner has seen the numbers and decided which graphics settings splitscreen will support. The numbers for four views decide whether Phase 10 is realistic. The list of screens that are hard to read must also be written, because it decides how much layout work Phase 6 has. This phase can stop the project, or only Phase 10, before the expensive work begins.

### Phase 1. Second local seat

1. Change `solo::Solo` from one client to a list of local clients, each with its own loopback and seat.
2. Extend `Server::free_seat` so that each local peer gets its own reserved seat.
3. Separate three meanings of "hosting" in the code: listening on a socket, having more than one player, and letting menus stop the world. Splitscreen has more than one player but no socket.
4. Give player 2 an id of their own, as described in "Working with Multi-PC co-op".
5. Let player 2 join and leave during play, through the host's seating orders. When they leave, their character follows the party on its AI, and a companion goes back to its AI.
6. Add a `kjk play --split` option that takes a movement script for each seat.

**Done when** a headless run moves two characters from two scripts, crosses an area change, saves, loads, and replays to the same result. After the load, player 2 has the same character again. Loading that save alone must give a normal single player game with player 2's character parked.

### Phase 2. Conversation rules

This phase touches only the simulation and can run beside Phases 1, 3 and 4.

1. Add a session rule, "one chooser", set when a splitscreen session begins. It follows the same path as the existing "Show chosen replies" rule.
2. With the rule on, give each conversation one chooser, as rule 4 says. Accept answers, skips and leaving only from the chooser.
3. Before a set of replies is offered in a spoken conversation that player 2 started, check every reply in it with `dialogue::story`. If one is a story reply, hand the conversation to player 1 with the existing `hand_to_host`. This brings the main character to the conversation when it is far away. Player 1's character is moved only when it stands farther away than the co-op rule's distance (`gather_beyond_m` in `data/rules/dialogue.toml`). Today's `gather` looks for a free place behind the character being talked to. At a handover it must look beside player 2's character instead, and turn player 1's character to face the speaker. When there is no free place or no way there, the character stays where it is and player 1 still chooses.
4. With the rule on, every conversation holds both players, computer terminals included, so the world is calm while it fills the screen. A terminal with "Full-screen terminals" off is the one exception. A handover must therefore never wait, as an online request does when the host is fighting. If the main character is down, player 1 still chooses and the character is not moved.
5. Turn off the features that no longer apply: marks on replies, showing a chosen reply before it runs, and the request card.
6. Keep the main character as the character that scripts see as the player. Quests, alignment and gender conditions therefore use the main character. Skill checks use the character who started the conversation, as they already do in co-op. Feat, ability and Force power checks use that character only in a game with players' own characters, as pull request 883 decides.
7. Hand the conversation to player 1 when the chooser leaves the game.
8. Add a file in `bumps/` for the new session rule, with the rule for reading old saves. It must come after the bump file of pull request 883. Update `docs/DIALOGUE.md` and `docs/COOP.md`.

**Done when** probes cover every row of the chooser table, a handover with the main character near, far away and down, skill checks after a handover, an answer from the wrong player, a chooser who leaves, and a trigger set off while the other player fights. Run the probes with player 2 as a companion and as their own character. The existing co-op conversation probes and the probes of pull request 883 must pass unchanged.

### Phase 3. Input for each player

1. Give each player an assigned device. Player 1 has the keyboard and mouse, or a gamepad. Player 2 has a gamepad.
2. Build `Actions` from the assigned device only. In single player, every device still belongs to the one player.
3. Keep key bindings, look speed, inverted look and vibration for each player.
4. Pause and show a message when an assigned gamepad disconnects.

Steps 1, 2 and 4 are done (`game::split_input`). Step 3 is done for every personal setting (`Settings::of_player` and `Settings::apply_for`). The settings file keeps them for each player (`p2.pad.jump`). The menu for them is part of Phase 6. Vibration for each player needs the player state of Phase 4.

**Done when** probes show that no button on one gamepad changes the other player's command, and that two gamepads work with no keyboard.

### Phase 4. Player state

Keep in each further player's world what is their own (`player_screens`), and run the systems that read it once more for that player, in this order:

1. The seat, and the camera of each player. Done (`play_view::further`).
2. The runner that changes the players' state places. Done. What the players share, such as the latest snapshot and the settings, stays where it is. The game's assets for the menus are in the first player's `Ui`, so they move from one player's `Ui` to the next while it draws.
3. Aim, targeting, lock-on and aim assist.
4. The action bar, the power wheel, the item keys, the selected power and use prompts. The keys and the stick of the first three work (probe `split_wheels_apart`). Drawing them is part of Phase 6.
5. `Ui`, `UiOpen` and `UiIntents`, so that an action from a menu is sent for the seat that opened it.
6. Screen effects that belong to one player, such as camera shake, screen flashes and speed blur, and the vibration of that player's controller.
7. The camera, rig, HUD and blur in `MinigameView`, which holds one player's race or gun today.

**Done when** each further player can aim, target and use everything in the list, and the single player replay and screenshot checks give the same results as before.

### Phase 5. Two views

1. Draw each player's view into its own image and put the two halves on the window. Draw a thin black line between the halves, like the one in Halo Infinite (owner, 2027-01-02). It is 2 pixels thick on a 1080p screen and grows with the height of the window. Take its pixels from both halves equally, so that it covers no part of a view or a HUD. Leave it out while one view fills the screen. Four players get a line in both directions.
2. Make the changes in the renderer table above, starting with the simplest version of each.
3. Let each player choose first person or third person, and change it at any time. One player can use first person while the other uses third person.
   - In first person the game moves the head of the player's own character to a drawing layer that belongs to that player. Every other player's camera draws that layer, so that only its own player misses the head (`first_person::camera_layers`, done).
   - Each player has an eye of their own, which follows the head and holds the gun up before it (`FirstPerson`, `Cast::eye`).
   - A character has one pose for all the views. A character whose player uses first person therefore holds a gun as first person needs it in the other player's view too.
   - Hide a character in the same way for a third person camera that is too close to it.
4. Change the field of view with the shape of each view, without a setting. Each half of a 16:9 screen is 32:9 when one is above the other. At today's vertical angle of about 65 degrees, the horizontal angle would be about 132 degrees. A vertical angle of 45 degrees gives about 112 degrees. Two halves side by side are 8:9, and a vertical angle of 80 degrees gives a horizontal one of about 73 degrees.
5. Turn off FSR, DLSS and frame generation in splitscreen, and say so in the graphics menu.
6. Let two players choose between one half above the other, which is the default, and two halves side by side. A half beside another is 960 pixels wide on a 1080p screen, so the HUD and the menus must also fit that shape in Phase 6.
7. Do not run the whole graphics pipeline once for each player (owner, 2027-01-02). Share every result that does not depend on where a camera looks, wherever the picture stays right.
   - Once for all the views: the simulation, the characters' poses, models and textures on the graphics card, compiled shaders, light probes, the shadow maps of lamps, the choice of level of detail, particles' movement, water and cloth.
   - Once for each view: which rooms are seen, the drawing of the scene itself, and effects that read the finished picture, such as ambient occlusion and bloom. Each works on a half with half the pixels.
   - Measure each pass in the bench with one view and with two. A pass that does not depend on the camera and still runs twice is a bug.

**Done when** two characters in different rooms both see correct rooms, lights, shadows and particles, and frame times stay within the limit agreed in Phase 0.

### Phase 6. HUD and menus

1. Draw each player's HUD and menu stack into their own half. Limit the pointer to the half of the player with the mouse.
2. Keep today's HUD layout, and give it the size of the player's part in place of the size of the window.
   - One above the other, a half of a 16:9 screen is 32:9. kjk already lays out the HUD and the menus for every shape from 4:3 to 32:9 (`draw::scale` and `draw::sized_width`), so the width needs no work. The HUD is sized by the height of the half. On a 1080p screen it is 67% as large as with the whole window, because the game never draws a layout pixel smaller than a screen pixel.
   - Side by side, a half of a 16:9 screen is 8:9. That is narrower than 4:3, the narrowest shape the layout is made for. The HUD and the menus are sized there as in a 5:4 window of the same width, so that nothing overlaps or is cut off (`draw::scale`, done). On a 1080p screen that is 71% as large as with the whole window.
   - Add a HUD size setting, which is each player's own.
3. Fix the screens that the window check of Phase 0 found hard to read. Only the height is a problem. Each half is 540 pixels high on a 1080p screen and 400 on a Steam Deck. Use the text scale first, and scrolling where that is not enough.
4. Define what happens when both players act on shared things. Credits and items belong to the party, so the simulation decides in seat order, and the other player's open menu refreshes.
5. Keep saving, loading, the galaxy map and party selection with player 1. Player 2 sees them greyed.
6. Open the options menu for the player who opened it, in their own half. Every personal setting there is that player's own, and changing it changes nobody else's. The personal settings are the bindings of the keyboard and the controller, the stick and mouse speed, the inverted look, the vibration, the camera with its glide and distance, aim assist, the reticles, the HUD's layout and text size, the HUD's messages, the effects on the view such as camera shake, and how the character holds a weapon (`settings::personal`). Graphics, sound volume and the rules of the game stay the same for everybody, because the players share the window, the speakers and the world. Mark those pages as shared. A further player starts with a copy of the first player's settings. The saving is done (`Settings::apply_for`), and the menu is not.
7. Give each player a power wheel of their own. It opens with that player's own button, lists the powers and items of that player's character, and answers only to that player's stick or mouse. Both players can have a wheel open at once. Neither wheel slows the world down, which is already the rule in a game of two or more players.
   - The wheel stands in the middle of its player's half, and no part of it may reach past the edge of that half. The wheel takes its size from the height of the half. It is as large as the half has room for, in both directions of the split and in every shape of window, and never larger than it is for one player (`screens::wheel::unit`).
   - A probe checks the largest wheel, with every entry and an open arc, in the halves of every shape of window from 4:3 to 32:9, one above the other and side by side.
8. Open character creation, the second class choice and the Your Character screen in the half of the player they are for.
9. Show shared messages once, and personal messages only in the half of the player they concern.

10. Give each player a colour, without asking them (owner, 2027-01-02). The colour goes by the player's number and comes from the interface colours of the game that is played (`data/ui/tokens.json`), which the code reads and does not repeat.

    | Player | In KOTOR 1 | In KOTOR 2 |
    |---|---|---|
    | 1 | KOTOR 1's blue (`color.k1.base`) | KOTOR 2's jade (`color.tsl.base`) |
    | 2 | Mint green (`color.player.k1-2`) | Light blue (`color.player.tsl-2`) |
    | 3 | Light steel (`color.player.k1-3`) | Pale gold (`color.player.tsl-3`) |
    | 4 | Lavender (`color.player.k1-4`) | Lavender (`color.player.tsl-4`) |

    Each game has four colours that go with its own palette (owner, 2027-01-02). The pinks of the gun actions were tried and left out, because they do not match the others. The colours after the first follow the controller menu in the pictures of the controller bindings pull request.

    - Use the colour for the player's number on the HUD and on the portraits, the frame of their portrait, their name over their character, their marker on the map and the minimap, and the partner arrow. Leave the other colours of the menus alone. Yellow already marks the chosen row in KOTOR 1's menus.
    - Show the player's number ("P2") on the HUD, on the portraits and beside the partner arrow, for people who cannot see the difference in colour. The minimap shows only the coloured arrows (owner, 2027-01-02). Red is left out, because it marks enemies.
    - `UiTokens::player` reads the table from the tokens file, so a mod that changes the interface colours changes these too.
11. Add a partner arrow, which points to another player who is off the screen (owner, 2027-01-02).
    - Use the code of the arrow that points to a target off the screen. `target_view::offscreen_arrow` finds the direction, `screens::hud::offscreen_arrow` draws the arrow, and `arrow_clear_of` keeps it off the HUD. The first of them reads the only scene camera, so it must take the camera of the player whose view it is for. Each arrow needs its own `ArrowState`.
    - Draw the arrow in the other player's colour, with their number and the distance in metres beside it. Both arrows can show at once. Keep them from covering each other, and let the target's arrow have its place first.
    - While the other player is on the screen, show their number in their colour over their character in place of the arrow.
    - Add a "Partner arrow" row to the Reticle Settings page (`screens::options::RETICLES`), off while unset, because the minimap already shows the other players and the arrow could be clutter (owner, 2027-01-02). It is a personal setting, so add its key to `settings::PERSONAL_ALONE`. The row is always shown, and its help says that it is for splitscreen, so that it can be set before a game starts.
12. Show the other players on the minimap (owner, 2027-01-02). Today it shows only an arrow for the player whose HUD it is on.
    - Draw the minimap's own arrow for each other player, in that player's colour and with no number, where their character stands. It turns with the way they face. Another player who is past the edge of the minimap has their arrow at the edge, in their direction. The arrow is left out when the other player is in another area.
    - Add the players to `MinimapView`, which `map_view::minimap` fills, and draw them in `screens::hud::minimap` under the player's own arrow. Use the same arrows on the full map page, in place of the plain circle of a party member that a player controls.
    - The minimap's code is the same in online co-op, so its players get the arrows too.
13. Show the other player's health on each HUD. The party portraits already show the health of every party member and the number of the player who plays them (`MemberView::hp`, `MemberView::played_by`). Check that they can be read in a half, and add the player's colour. Build a separate health bar only if they cannot.

**Done when** one player can fight while the other uses every menu, and both players can have a menu open at once. Computer terminals are checked in Phase 7. Headless screenshots must cover each menu at 1920x540 and 1280x400, the party bar with four to six portraits, and character creation.

### Phase 7. Full-screen conversations and cutscenes

1. Add one place that decides the layout of the screen: split or full. It reads the conversation, movie, loading and game over states.
2. On a change to full, hide both HUDs and menus, start the full-size camera and give the input to the chooser. Done: the chooser answers, skips and leaves with their own devices (`game::split_talk`), also on a computer's screen and on its camera pictures. What the other players press picks nothing.
3. On a change back to split, restore both cameras behind their characters and reopen the hidden menus.
4. Ignore buttons that are still held when the layout changes. A player who was attacking must not pick a reply by accident. Do the same for player 1 at a handover, and show "Player 1 is choosing" clearly.
5. Use a short fade between the two layouts. Do not split the screen for a moment between two conversations that follow each other. Use the same short fade at a handover that moves player 1's character, so that nobody sees it appear. A handover that moves nobody has no fade.
6. Let either player skip a movie, and only the chooser skip conversation lines.
7. Add the "Full-screen terminals" setting, on by default. It applies to both players. A terminal's security cameras follow the same setting as the terminal itself (owner, 2027-01-02). With the setting on, a camera's picture fills the whole window. With it off, the picture stays in the half of the player who uses the terminal. Build the terminal in one half after the full-screen terminal works. That player's view draws from the security camera for as long as the line lasts. The room the camera shows may be far from both characters, so it must be added to the visible rooms. The other player is not held.
8. Build the conversation screen so that it draws into the area of one player or into the whole window. Its camera, its text and its replies take the size of that area and the player it belongs to, and nothing in it assumes one conversation at a time. The terminal in one half uses the same code. Keep a conversation in one half behind a developer setting, off by default. After the two-player playtest it becomes the setting "Full-screen dialogue" on the Splitscreen Settings page, on by default. The setting changes side conversations only. With it off, a side conversation stays in the part of the player who started it, and the other players play on. Story conversations and cutscenes always take the whole window. The rule that tells a side conversation from a story conversation is still to be written, and has to be decided before the conversation opens. The simulation already runs separate conversations for two players at once (`OneScreen::Off`, the rules of online co-op), so later work only has to turn them on. Scenes that the game starts always take the whole window.

**Done when** both players have started a story conversation, player 1 has taken one over from player 2, and the players have finished a trigger scene, a cutscene with its own camera, a computer terminal with its security cameras, a cutscene started from a computer terminal, and a conversation that changes the area. With "Full-screen terminals" off, one player can use a terminal and watch its security cameras while the other fights. With the developer setting on, each player can talk to a different character at the same time, each in their own half.

### Phase 8. Sound, joining and minigames

1. Play each world sound once, as loud as the nearer player hears it. With the halves side by side, turn it a little toward that player's side of the speakers. With one half above the other, keep the direction the nearer player hears. Play music and conversations once.
   - Give each player's own sounds (a menu, a notification, a level gained) a small difference in pitch, so that the players can tell whose half a sound came from. Side by side, they also come from that player's side. Playing them on the speaker of a controller that has one is a later addition, because the game's input library (gilrs) offers no way to do it.
2. Add "Splitscreen" to the main menu, with a screen where player 2 presses a button to join and then creates a character, picks a saved one or picks a companion. Reuse the lobby and its rules from pull request 883, with player 2 in the second slot. Each slot records whether its player is on this computer or online, so that Phase 11 does not have to change the slots. In a new game, both players create their characters at the same time, each in their own half. Let player 2 also join from player 1's pause menu.
   - Let a further player leave from their own pause menu (owner, 2027-01-02). Their companion goes back to its AI (`Solo::remove_player`, done). When one player is left, the picture, the HUD and the menus take the whole window again, and the game runs as it does for one player, without the extra images. The setting of who has which controller is kept for the next time. A player can join again in the same way without a restart. Today the number of players is set only at the start (`split_views::set_players`), so it must be able to change during play.
3. Add a Splitscreen Settings page to the options, built from the same list, font and sounds as the other options pages (owner, 2027-01-02). It opens from the last row of the Interface page. The owner suggested the camera page. That page already has nine buttons in a fixed space, and the list of the Interface page scrolls.
   - Done: "Split" (top and bottom, or left and right), "Assign Screens", and "Assign Controllers".
   - Done: "Three players" chooses between one wide view and equal views (owner, 2027-01-02). One wide view is the default. Player 1 has the whole top half, player 2 the bottom left quarter and player 3 the bottom right quarter. With equal views, player 1 has the top left quarter, player 2 the top right quarter, and player 3 a quarter at the bottom in the middle, with black on both sides.
   - Done for player 1's menus: "Full-screen menus" is off by default (owner, 2027-01-02). When it is on, an open menu fills the whole window and the game pauses for everybody. The menus of players 2 to 4 follow the same setting once they exist (Phase 6).
   - Done: The Assign Screens page says which part of the screen each player has (owner, 2027-01-02). Its first row chooses two, three or four players, and each number of players keeps its own arrangement. A player who takes another player's part changes places with them. Without a change, player 1 has the top half, the left half or the top left quarter.
   - An arrangement does not change the frame rate (owner, 2027-01-02). The game draws the same views at the same sizes and in the same order, and only the place of each picture on the window differs. To confirm it on a graphics card, run `kjk bench --split --gpu --label split-swapped` with `display.split_places_2` set to `21` in the settings file, and compare it with the run named `split`.
   - Each of these pages takes less than 0.02 ms of processor time in a frame (owner, 2027-01-02). The probes `splitscreen_menus_time` and `split_devices_time` measure it.
   - Done: The Assign Controllers page lists the keyboard with the mouse and every connected controller. Each one can be given to any player. A device belongs to one player at a time, so giving it to another player takes it from the first. Selecting a controller's row makes that controller vibrate, so that its player feels which one it is (owner, 2027-01-02). The box beside a device is also ticked while a button on it is held down, which works for controllers that cannot vibrate.
   - Each of these rows is added when its feature works: "Full-screen terminals" (Phase 7), "Partner health", "Partner arrow" (the same setting as in the Reticle Settings) and "HUD size" (Phase 6), "Pause when a controller disconnects" (on by default), and "Share rumble", which makes the controllers of both players vibrate at a large explosion near them (off by default).
   - **Who changes which settings** (proposed after the owner's question, 2027-01-02). The main menu cannot know how many players will play, so it never asks which player's settings are being changed.
     - The options of the main menu are player 1's, together with the settings that everybody shares: graphics, sound, the split and the controllers.
     - Players 2 to 4 change their own settings during play, from their own pause menu. That menu shows the shared settings greyed, with the words "Player 1 sets this".
     - A player who has joined on the join screen can open the options there too, and changes only their own. So everybody can set their controls before the game starts.
     - The game keeps each player's settings by their number. Player 2's settings are there again the next time a player 2 joins. A player 2 who never changed anything starts with a copy of player 1's settings.
   - **Nobody can lock themselves out by changing the controllers** (owner, 2027-01-02).
     - Done: In the main menu, every controller and the keyboard work, whoever they were given to. This is also so after a splitscreen game goes back to the main menu.
     - Done: During a splitscreen game, a player who gives away their only device gets one of the other player's in exchange. If no button was ever pressed on any device of the other player, nothing changes.
     - Still to do with joining: a player gets a controller by pressing a button on it, so the only controller is never given to player 2 while player 1 has no keyboard.
   - The Assign Controllers page also opens from the join screen. The assignment is saved. Without one, the second player has the last controller connected, and the first player has the keyboard, the mouse and the remaining controllers.
   - When a player's controller disconnects during play, pause the world for everybody and name the player in their own half, for example "Player 2, reconnect your controller" (owner, 2027-01-02). This is the one case in splitscreen where one player stops the world for the other.
   - Play goes on when that controller comes back, or when the player presses a button on another controller that nobody uses. The other player can also choose to go on alone, and the game's own AI then plays the companion of the player who left.
   - A player who can also use the keyboard keeps playing with it, without a pause. A network game does not pause, and shows only the message.
4. Pazaak opens in the half of the player who plays it.
5. Split swoop races. The simulation already gives each seat its own race on the same track.
   - Each half shows its own player's swoop, camera, HUD and speed blur, and the other swoop as a ghost. The same swoop is solid in one half and a ghost in the other, so each view needs its own copy of it.
   - A player who finishes first keeps their half until the race ends. The existing wait of up to 20 seconds for the other player stays.
   - Play the engine sounds of both swoops, and the music and the countdown once.
6. Split turret sections. The simulation already gives each seat its own gun on the same ship.
   - Each half shows its own player's gun, aim, compass and radar. Both halves show the same fighters, every bolt and the ship's shared hit points.
   - The gun model follows a different aim in each half, so each view needs its own copy of it.
7. Extend `kjk play --split` to run a race and a turret section with one script for each seat.
8. Write the player guide, and add splitscreen to the README and the options help.
9. Let a player jump to another player with "Go to partner" in their pause menu (owner, 2027-01-02). It helps a player who is stuck or far behind.
   - The simulation moves the character, so that replays and saves agree with it. Use the code that places player 1 beside player 2 at a takeover of a conversation, and hide the move with a short fade in that player's half only.
   - Refuse it while either player is in a fight, a conversation, a minigame or a scene, while either is down, or while no free place is found beside the partner. Say why in that player's half.
   - Add probes for the move and for each refusal.

**Done when** two people can start, join, play, save and quit using only the menus. Both games' swoop races and turret sections must also be finished in splitscreen, each player seeing their own swoop or gun.

### Phase 9. Full playtest

1. Play the Endar Spire, Taris and Dantooine in KOTOR 1, and Peragus and Telos in KOTOR 2, with two gamepads.
2. Run long sessions to look for memory growth, and bench the busiest areas.
3. Bring back occlusion queries, light tiles and DLSS for each view if the measurements call for them.

**Done when** no problem that blocks progress is open. The splitscreen option is then shown to everyone.

### Phase 10. Three and four players

This phase starts after the two-player version is released, and only if Phase 0 showed that four views are fast enough.

1. Add the layouts. Four players get one quarter of the screen each. Three players get one wide area on top for player 1 and two quarters below, or three equal quarters with the third at the bottom in the middle. Done: the places of the views on the window (`split_views::Layout`).
2. Let the layout change when a player joins or leaves during play.
3. Give each view its own light list and shadow casters. Today at most 32 lights and 32 shadow casters are chosen for one camera, and four players in different rooms would compete for them.
4. Lay out the HUD and every menu for a quarter of the screen. That is 960x540 on a 1080p screen and 640x400 on a Steam Deck. Decide whether a Steam Deck's own screen supports more than two players.
5. Extend the join screen to four players. Players 3 and 4 get their own ids in the same way as player 2.
6. Draw the markers and the partner arrows of all the other players in each view, each in that player's colour.
7. Lower the graphics settings for three and four views, by the amounts that Phase 0 and new benches call for.
8. Playtest how often conversations stop the other players. With four players, any of them can start one.

**Done when** four people can join, play through two areas, talk, save, load and quit, with frame times inside the limit the owner agreed.

### Phase 11. Splitscreen with online play

This phase starts once Phases 8 and 9 are done, and does not wait for Phase 10. Its two halves are separate commits, so that the second can become a pull request of its own.

Online friends join a splitscreen host:

1. The lobby shows the host's local players and the online players in the same slots. All of them count towards the lobby's player limit.
2. The rule that one conversation holds every player (`OneScreen`) applies to the whole session today. Make it apply only to the players who share a screen. Online players keep the rules of online co-op. Where players who share a screen and an online player are in one conversation, those who share the screen have one chooser among them, and the online player takes part as in online co-op.
3. A full-screen menu or a disconnected controller does not pause the game while an online player is in it.
4. Only the players on this computer have a part of the window. An online player never takes one, and sees their own game on their whole screen. Two local players and two online players therefore have a window split in two. Add a probe for this.

A splitscreen pair joins another player's game:

5. `net_join` has one player today. Give each further player there a connection, a character and a view of their own.
6. The host's game is told which of its online players share a screen, so that the conversation rule of step 2 holds for them too.

**Done when** two players on one computer and one online player can play through an area, talk, use a terminal, save and load, both with the pair hosting and with the pair joining. Online co-op without splitscreen must not change.

## Order of work

Start from upstream's `main`, not from this fork's. The fork's `main` is from 2026-12-11, and upstream has since moved files and split crates. For example, the `launcher` crate became `kjk`.

Phase 0 comes first. Phase 3 and the start of Phase 4 can follow at once. Phases 1 and 2 can run beside them once pull request 883 has merged. Phase 5 needs the split of `View` from Phase 4. Phase 6 needs Phases 3, 4 and 5. Phase 7 needs Phases 2, 5 and 6. Phases 8 and 9 finish the two-player version. Phase 10 comes after its release. Phase 11 needs Phase 8 and can come before Phase 10.

The first version that two people can try is the end of Phase 5. It has two playable views, and no finished HUD for player 2.

## Testing

- `kjk play --split` runs headless with one script for each seat, so most checks need no gamepads.
- Each simulation rule gets probes. Permanent tests go in `crates/approved_tests`, and the owner approves each one by name first.
- After each phase, run the determinism check, the single player replays, `cargo xtask duo` and `cargo xtask lobby`. Splitscreen must not change their results, apart from the format change recorded in `bumps/`.

## Main risks

1. **Frame rate.** The scene is drawn twice, and nobody has measured the cost. Phase 0 answers this first.
2. **Four views.** The computer prepares and draws the scene four times, even though the number of pixels stays about the same. Phase 10 can be dropped without losing any of the two-player work.
3. **Phase 4 conflicts with other work.** It touches the files that change most often. Small pull requests, merged quickly, limit this.
4. **Low halves.** The width of a half is already supported, but KOTOR's menus are 600 pixels high. They shrink by about 10% in a half of a 1080p screen, and by about a third in a half of a Steam Deck. The window check of Phase 0 shows which screens become hard to read. Halves of 1440p and 4K screens are 720 and 1080 pixels high, and should be fine.
5. **Changes to pull request 883.** It is still open, so its names and rules can change. Check the table in "Working with Multi-PC co-op" when it merges.
6. **Scripts that expect the main character nearby.** When player 2 starts a conversation far away, scripts that move or turn the player act on player 1's character. The character is therefore brought to the conversation when player 1 takes over.

## Questions for the owner

**Is the existing list of story replies right for the handover?** Recommended: start with it. It is broad, and includes a reply that gives or takes a few credits. If player 1 takes over too often in Phase 9, use a shorter list for splitscreen, such as quests, alignment, party members and travel.

**Should minor conversations stay in one half later?** Decide this after the playtests of Phase 9. A conversation would count as minor while a player started it, it is not a staged scene, and none of its replies is a story reply. It would go full screen at the first story reply.

## Decisions made

- Every conversation takes the whole screen in the first release, also a short talk with a guard or a shopkeeper (owner, 2027-01-01).
- Player 1 takes over from player 2 at the first set of replies that includes a story reply, and chooses for the rest of that conversation (owner, 2027-01-01). This replaces the earlier rule that the player who starts a conversation picks every reply.
- At a takeover, player 1's character is placed beside player 2's character, and a short fade hides the move (owner, 2027-01-01).
- The first release is for two players. Phases 1 to 7 must not assume exactly two, and Phase 10 adds three and four players (owner, 2027-01-01).
- Everyone is moved to a conversation only for scenes that the game starts. When a player starts one by talking to someone, the other player stays where they are. Player 1's character is moved only when player 1 takes over from player 2 (owner, 2027-01-01).
- A computer terminal takes the whole screen, with its security cameras and any cutscene that it starts. The player who used it chooses its replies (owner, 2027-01-01). This replaces the earlier decision to keep terminals in one half. A setting, on by default, can turn it off (owner, 2027-01-01).
- A thin black line separates the halves, and it covers no part of a HUD. The owner asked to follow what other games do. Ready-made splitscreen kits for Unity and Unreal draw a thin line between the views. Players of Call of Duty: Black Ops III on PC reported that its bar hid the timer, so the line here has pixels of its own. Our sources did not describe the line of other big games (2027-01-01).
- The halves do not merge when the two characters stand close together, as they do in Baldur's Gate 3 since its Patch 7. Each player here turns their own camera behind their character, and a merged view would take that away from one of them (2027-01-01).
- The conversation screen can also draw in one half, so that later work can add separate conversations for two players at once. Every conversation still takes the whole screen by default (owner, 2027-01-02).
- Each player has their own settings wherever that makes sense, not only controls, and changes them in the menu (owner, 2027-01-02).
- The halves can be one above the other or side by side, the field of view follows the shape of the view, and the line between them stands out (owner, 2027-01-02).
- Each player chooses first person or third person for their own view (owner, 2027-01-02).
- The HUD and the menus stand where they do for one player in a window of the same shape as the player's part (owner, 2027-01-02).
- Each player's power wheel works as it does for one player and stays inside that player's part of the window (owner, 2027-01-02).
- Each player's own sounds can be told apart, and world sounds follow the nearer player (owner, 2027-01-02).
- The views share the simulation, the shadow maps and the level of detail where they can (owner, 2027-01-02).
- Each controller, and the keyboard with the mouse, can be given to any player from 1 to 4 (owner, 2027-01-02).
- Six additions (owner, 2027-01-02): a pause when a controller disconnects, a colour for each player, an arrow to a partner off the screen, "Go to partner", the partner's health on the HUD, and one full view when one player is left.
- The partner arrow reuses the arrow for a target off the screen, and has a row of its own in Reticle Settings, off by default (owner, 2027-01-02).
- The minimap and the map show the minimap's own arrow for each other player, in that player's colour and without a number (owner, 2027-01-02).
- Player colours are given out by the game, from the colours of KOTOR 1's and KOTOR 2's interfaces (owner, 2027-01-02).
- Menus leave the world running (owner, 2027-01-01). Only a disconnected controller pauses it.
- Swoop races and turret sections are split from the first release (owner, 2027-01-01).
