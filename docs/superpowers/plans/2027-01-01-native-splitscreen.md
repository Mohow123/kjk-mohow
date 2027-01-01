# Native Splitscreen Plan

Status: proposed. Nothing here is built yet. This plan comes from reading the code. No build, bench or playtest was run for it.

## Goal

Two players play one game on one computer, in one window. Player 1 has the top half of the screen and player 2 has the bottom half.

- Each player has their own camera, HUD and menus. One player's menu never covers, pauses or takes input from the other player's half.
- A conversation or a cutscene takes the whole screen. The screen splits again when it ends.
- The player who entered the conversation chooses every reply. There is no vote, and no reply needs the other player's approval.

## Rules of play

1. Player 1 sits in seat 0 and plays the main character. Player 2 sits in seat 1 and plays a companion. With no free companion, player 2 flies the remote droid, as a co-op guest does today.
2. Opening a menu does not stop the world. The character of the player in the menu stands still and can be attacked. The Pause key still pauses the game for both players.
3. Both halves are split during play. The whole screen is used for conversations, cutscenes, movies, loading screens, the main menu and the game over screen.
4. The chooser of a conversation is decided when it starts:

| How the conversation starts | Who chooses |
|---|---|
| A player uses a character or an object | That player |
| A player's character walks into a trigger | That player |
| The game starts it and no player caused it | Player 1 |
| One conversation leads straight into another | The chooser of the first one |

5. Only the chooser's device picks replies, skips lines or leaves the conversation. The screen shows the chooser's name beside the replies.
6. If the chooser disconnects their gamepad, the game pauses and asks for it. If player 2 leaves the game, player 1 becomes the chooser.
7. A menu that is open when a conversation starts is hidden, and it comes back on the same page afterwards. A store or a container closes instead, because its stock can change during the conversation.
8. Short lines spoken over play (barks) do not take the whole screen.
9. A computer terminal opens in the half of the player who uses it, because it works like a menu. Only that player chooses its replies.

The first version is for two players on one computer. Splitscreen together with online guests, a left and right split, and more than two local players are not included.

## What the code already has

- The simulation supports several seats, and companions, stores, pazaak, pauses and area changes know which seat they belong to.
- `solo.rs` already joins a local client to a local server in one process. `Server::in_process` already accepts a list of local peers.
- The host's own client predicts nothing, because the host steps the world in the same frame. A second local client can work the same way.
- In a hosted game, menus already leave the world running (`menu_holds_world` in `sim_host.rs`).
- `Snapshot::talk_for(seat)` already says which conversation a seat should see.

## What has to change

### Conversations need a new rule

Today's co-op rules do not match rule 4:

- When a guest picks a reply that moves the story, the reply is not taken. The guest's game asks the host to join, and the host then answers (`Step::ask` in `script/dialogue/answers.rs`).
- A conversation started by the game listens to the main character's player, even when the guest walked into the trigger.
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

### Player state becomes components on a player entity

Each local player is an entity with a `LocalPlayer { seat, half }` component. Their `Actions`, aim, target, lock-on, camera rig and `Ui` become components on that entity. Systems loop over the players. A game with one player has one such entity and behaves as it does now.

The alternative was to keep the global resources and run the same systems twice, swapping the resources in between. That is quicker to start, but it is not safe here. The game crate has over 160 uses of `Local` system state, which both runs would share, and a message reader would give each message only to the first run.

### Each view draws into its own image

Each player's camera draws into an off-screen image the size of one half. A last camera puts the two images and the menus on the window. Headless runs already draw the scene into an image.

The alternative was two cameras with viewports on the window. Some full-screen passes already respect a viewport, but not all of them have been checked. With separate images, each pass can keep treating its target as the whole screen. The cost is one extra copy for each frame.

A game with one player keeps today's path, with no extra copy.

### Conversations use one full-size camera

When a conversation takes the screen, both half views stop drawing and one full-size view starts. A conversation therefore costs the same as it does in single player.

## Phases

Each phase can be merged on its own and must leave single player and online co-op unchanged. The splitscreen option stays hidden until Phase 7 is done.

### Phase 0. Performance test

1. On a throwaway branch, draw the scene twice into two half-height images, with FSR, DLSS, frame generation and occlusion queries off.
2. Run `kjk bench` with the same scenes, settings and computer for one full view and for two half views.
3. Record the frame time of both, separately for the CPU and the GPU.

**Done when** the owner has seen the numbers and decided which graphics settings splitscreen will support. This phase can stop the project before the expensive work begins.

### Phase 1. Second local seat

1. Change `solo::Solo` from one client to a list of local clients, each with its own loopback and seat.
2. Extend `Server::free_seat` so that each local peer gets its own reserved seat.
3. Separate three meanings of "hosting" in the code: listening on a socket, having more than one player, and letting menus stop the world. Splitscreen has more than one player but no socket.
4. Let player 2 join and leave during play. Their companion goes back to its AI when they leave.
5. Add a `kjk play --split` option that takes a movement script for each seat.

**Done when** a headless run moves two characters from two scripts, crosses an area change, saves, loads, and replays to the same result.

### Phase 2. Conversation rules

This phase touches only the simulation and can run beside Phases 1, 3 and 4.

1. Add a session rule, "the starter chooses", set when a splitscreen session begins. It follows the same path as the existing "Show chosen replies" rule.
2. Add a `chooser` to `Conversation`. Fill it from the body that used the object, from the body that entered the trigger, or from the parent conversation. Otherwise it is player 1.
3. With the rule on, accept answers, skips and leaving only from the chooser. Accept story replies from the chooser without asking the host in.
4. With the rule on, every conversation except a computer terminal holds both players, so the world is calm while it fills the screen.
5. Turn off the features that no longer apply: marks on replies, showing a chosen reply before it runs, and asking the host in.
6. Keep the main character as the character that scripts see as the player. Skill checks, alignment and gender conditions therefore use the main character, even when player 2 chooses.
7. Hand the conversation to player 1 when the chooser leaves the game.
8. Add a file in `bumps/` for the snapshot and save change, with the rule for reading old saves. Update `docs/DIALOGUE.md` and `docs/COOP.md`.

**Done when** probes cover every row of the chooser table, a story reply taken by player 2, an answer from the wrong player, a chooser who leaves, and a trigger set off while the other player fights. The existing co-op conversation probes must pass unchanged.

### Phase 3. Input for each player

1. Give each player an assigned device. Player 1 has the keyboard and mouse, or a gamepad. Player 2 has a gamepad.
2. Build `Actions` from the assigned device only. In single player, every device still belongs to the one player.
3. Keep key bindings, look speed, inverted look and vibration for each player.
4. Pause and show a message when an assigned gamepad disconnects.

**Done when** probes show that no button on one gamepad changes the other player's command, and that two gamepads work with no keyboard.

### Phase 4. Player state

This is the largest phase, and it changes nothing a player can see. Merge it as a series of small pull requests, in this order:

1. The `LocalPlayer` entity and `OwnSeat`.
2. Aim, targeting, lock-on and aim assist.
3. The split of `View` into shared characters and one camera rig for each player.
4. The action bar, the selected power and use prompts.
5. `Ui`, `UiOpen` and `UiIntents`, so that an action from a menu is sent for the seat that opened it.
6. Screen effects that belong to one player, such as camera shake, screen flashes and speed blur.

**Done when** the player state listed above no longer lives in global resources, and the single player replay and screenshot checks give the same results as before.

### Phase 5. Two views

1. Draw each player's view into its own image and put the two halves on the window.
2. Make the changes in the renderer table above, starting with the simplest version of each.
3. Hide a character for the camera that is too close to it, but not for the other player's camera.
4. Add a field of view setting for splitscreen. Each half of a 16:9 screen is 32:9. At today's vertical angle of about 65 degrees, the horizontal angle would be about 132 degrees. A vertical angle of 45 degrees gives about 112 degrees.
5. Turn off FSR, DLSS and frame generation in splitscreen, and say so in the graphics menu.

**Done when** two characters in different rooms both see correct rooms, lights, shadows and particles, and frame times stay within the limit agreed in Phase 0.

### Phase 6. HUD and menus

1. Draw each player's HUD and menu stack into their own half. Limit the pointer to the half of the player with the mouse.
2. Lay out the HUD for a short, wide area. Each half is 1920x540 on a 1080p screen and 1280x400 on a Steam Deck.
3. Check every menu at those sizes. Scale a menu down to fit, and give it scrolling where the text would become too small to read.
4. Define what happens when both players act on shared things. Credits and items belong to the party, so the simulation decides in seat order, and the other player's open menu refreshes.
5. Keep saving, loading, the galaxy map and party selection with player 1. Player 2 sees them greyed.
6. Show shared messages once, and personal messages only in the half of the player they concern.

**Done when** one player can fight while the other uses every menu, and both players can have a menu open at once. Headless screenshots must cover each menu at 1920x540 and 1280x400.

### Phase 7. Full-screen conversations and cutscenes

1. Add one place that decides the layout of the screen: split or full. It reads the conversation, movie, loading and game over states.
2. On a change to full, hide both HUDs and menus, start the full-size camera and give the input to the chooser.
3. On a change back to split, restore both cameras behind their characters and reopen the hidden menus.
4. Ignore buttons that are still held when the layout changes. A player who was attacking must not pick a reply by accident.
5. Use a short fade between the two layouts. Do not split the screen for a moment between two conversations that follow each other.
6. Let either player skip a movie, and only the chooser skip conversation lines.

**Done when** both players have started and finished a story conversation, a trigger scene, a cutscene with its own camera, and a conversation that changes the area.

### Phase 8. Sound, joining and minigames

1. Play each world sound once, from the position of the nearer player. Play music, conversations and menu sounds once.
2. Add "Splitscreen" to the main menu, with a screen where player 2 presses a button to join and picks a companion. Reuse the rules of the co-op lobby. Let player 2 also join from player 1's pause menu.
3. Pazaak opens in the half of the player who plays it.
4. Swoop races and turret sections show player 1's view on the whole screen in the first version. The simulation already gives each seat its own race and its own gun, so they can be split later.
5. Write the player guide, and add splitscreen to the README and the options help.

**Done when** two people can start, join, play, save and quit using only the menus.

### Phase 9. Full playtest

1. Play the Endar Spire, Taris and Dantooine in KOTOR 1, and Peragus and Telos in KOTOR 2, with two gamepads.
2. Run long sessions to look for memory growth, and bench the busiest areas.
3. Bring back occlusion queries, light tiles and DLSS for each view if the measurements call for them.

**Done when** no problem that blocks progress is open. The splitscreen option is then shown to everyone.

## Order of work

Phase 0 comes first. Phase 1, Phase 2, Phase 3 and the start of Phase 4 can then run side by side. Phase 5 needs the split of `View` from Phase 4. Phase 6 needs Phases 3, 4 and 5. Phase 7 needs Phases 2, 5 and 6. Phases 8 and 9 come last.

The first version that two people can try is the end of Phase 5. It has two playable views, and no finished HUD for player 2.

## Testing

- `kjk play --split` runs headless with one script for each seat, so most checks need no gamepads.
- Each simulation rule gets probes. Permanent tests go in `crates/approved_tests`, and the owner approves each one by name first.
- After each phase, run the determinism check, the single player replays, `cargo xtask duo` and `cargo xtask lobby`. Splitscreen must not change their results, apart from the format change recorded in `bumps/`.

## Main risks

1. **Frame rate.** The scene is drawn twice, and nobody has measured the cost. Phase 0 answers this first.
2. **Phase 4 conflicts with other work.** It touches the files that change most often. Small pull requests, merged quickly, limit this.
3. **Menus made for 4:3 screens.** KOTOR's menus may be hard to read at 400 or 540 pixels high. Try the inventory and the level-up screen first, because they hold the most text.
4. **Scripts that expect the main character nearby.** When player 2 starts a conversation far away, scripts that move or turn the player act on player 1's character. Question 1 below covers this.

## Questions for the owner

Each question has a recommended answer, and the plan assumes it.

1. **Should the other player be moved to a conversation?** Recommended: move them for scenes that the game starts, as co-op does today. For a conversation that a player starts by talking to someone, leave the other player where they are. Player 1's character is moved only when player 2 takes a reply that affects the story, because those scripts can need the main character nearby.
2. **Should a computer terminal stay in one half?** Recommended: yes, as rule 9 says.
3. **Should menus leave the world running?** Recommended: yes, because pausing would interrupt the other player.
4. **Is it acceptable for races and turrets to show only player 1's view at first?** Recommended: yes.
