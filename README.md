# Rusted Mic

An unofficial Rust port of [Friday Night Funkin'](https://github.com/FunkinCrew/Funkin)
by The Funkin' Crew, translated from the game's open-source Haxe code (Apache-2.0).
It is a native program for Windows and Linux (wgpu + cpal) that plays the real game's songs and
charts with the original judgement, scoring, menus and options.

> **You need your own copy of Friday Night Funkin'.** This repository and its
> releases contain **no game assets**: no art, music, sounds, charts, fonts or
> videos. On first launch Rusted Mic asks for the folder of your installation
> (itch.io or a self-built copy, version 0.8.x) and packs its `assets`
> folder into `assets.pak` next to the executable. Without it the game will not
> start. Get the game on Steam or
> [itch.io](https://ninja-muffin24.itch.io/funkin), or build it from the
> [official source](https://github.com/FunkinCrew/Funkin).

- **Platform:** Windows 11, x86_64 (Windows 10 should work but is untested), and
  Linux x86_64 (built on Ubuntu 26.04, needs glibc 2.43+; lightly tested). Everything uses portable crates
  or has a Linux code path.
- **Version:** 0.4.0, a pre-release. See *What's new in 0.4.0* below.
- **Status:** early and incomplete. See *How much is ported* and *Known issues*.

## Credits

- **Friday Night Funkin'** is made by [The Funkin' Crew](https://github.com/FunkinCrew):
  ninjamuffin99 (programming), PhantomArcade (animation), evilsk8r (art),
  Kawai Sprite (music) and the many contributors to the
  [Funkin' repository](https://github.com/FunkinCrew/Funkin/graphs/contributors).
  The game logic here is a translation of their code. All credit for the game's
  design belongs to them.
- Ported from upstream commit `94ee0f2a9386d80e445be39ee2ed4b4a630cfbac`
  (the 0.8.7 source). It is tested against the 0.8.6 release's assets.
- Rusted Mic is not affiliated with or endorsed by The Funkin' Crew Inc.
  Please support the original game.

## How much is ported

Roughly **85% of the game** is translated, judged by feature rather than line
count. The original has about 122,000 lines of Haxe; this port is about 65,000
lines of Rust (about 12,000 of them the chart editor). Everything the player
sees is ported except a few corners listed in the table. The chart editor is
ported too; the original's other editors (animation, stage, character offsets
and the rest), mobile code and the Newgrounds integration are not, and count
as 0%. The game's own `.hxc` scripts, and V-Slice mods' scripts, are not
ported: they run unchanged through the built-in interpreter (see *Mods*).

| Area | Ported | Notes |
|---|---|---|
| Chart loading, conductor, BPM / time-signature changes | 100% | All 2.x song data, variations and difficulties |
| Judgement, scoring, health, combo, ranks | 100% | PBOT1 curve and hit windows, hold bonuses and drop penalties |
| Notes, holds, strumlines, note styles (incl. pixel) | 100% | Note splashes and hold covers from the note style; bad and shit hits stay on screen half see-through and desaturated; the arrows fade in at the start, and a restart sends the notes away and back in |
| HUD: health bar, icons, score, popups, countdown | 100% | The score text spaced like the original's bitmap font; note-style offsets on ratings, combo numbers and countdown sprites; `onCountdownStep` / `onCountdownEnd` (cancellable); icon `bopEvery` / `bopAngle` tilt, tall icons, and the 9 key's old Boyfriend icon |
| Stages and characters | 100% | Drawn and animated, including Animate atlases. Stage and character scripts run through the `.hxc` interpreter (script-fetched characters, sprite groups and `recycle`, skewed sprites, backdrops, trails, flickers, `FlxText` and lip-sync sprites inside atlases included), with `onGameOver`, internal charts such as Stress's `picospeaker`, and the suffixes the player's script picks for the game over and pause music |
| Song events (camera focus, zoom, bops, animations) | 100% | All the base game's events (`FocusCamera`, `ZoomCamera`, `SetCameraBop`, `PlayAnimation`, `ScrollSpeed`, `SetHealthIcon`, `SetTargetBopSpeed`), with the original's rules: scripts see `onSongEvent` first and can cancel it, a scripted event of the same id replaces the built-in one and hears every script event, events over a second late are dropped unless they set `processOldEvents`, an unknown ease does nothing, and a forced `PlayAnimation` brings a muted Boyfriend's voice back for that animation |
| Pause menu | ~90% | Resume, restart, change difficulty, practice mode, offset hotkeys; the cutscene, dialogue and chart-editor playtest pause menus |
| Options (preferences, controls, lag adjustment, clear save) | 100% | Plus Middlescroll, Hide Opponent Notes, Ghost Tapping, and the Psych Engine, Leather Engine and Forever Engine HUDs (all off by default; only one HUD at a time), and Note Splashes and Antialiasing toggles (on by default). Gamepads work everywhere, with the original's default buttons, and Controls gets the Keyboard / Gamepad bar when one is connected |
| Title screen, main menu | 100% | Hue shift on Left / Right, the cheat code, the Y-key window wiggle, and the attract trailers after 37.5 s (hold any key to skip); the main menu's version watermark and exit timing. Merch opens the store page |
| Freeplay | 100% | Song list (the levels' songs, week by week), difficulties with their dots, previews and DJ, for Boyfriend and Pico (with Pico's DJ, card and style), album art, difficulty stars and OST names, saved scores, clear percentages and rank badges (perfect gold sparkles), the letter sort (Q / E) and favourites (F, saved in `save.json`), the NEW badge from song scripts' `isSongNew`, the instrumental picker for songs with alternate instrumentals, held Up / Down and the mouse wheel, the DJ's AFK and TV animations, fist pump and new-unlock animations, the rank animation after a better result, the slide to and from character select, the DJ's own script (`freeplayDJ.scriptClass`: Boyfriend's TV channel-surfing and its sounds), the backing cards run from their scripts (`BackingCard`: Boyfriend's scrolling texts, Pico's weapon loops, and each card's confirm animation) and the freeplay script events for modules, the card and the DJ |
| Character select | 100% | Opened with Tab in freeplay: the grid, locks, both characters and their partners, Nene's speaker visualizer, cursors and sounds. The first visit plays the lights video, then each newly unlocked character's lock opens (remembered in `save.json`). The nametag's mosaic on switching, and the music winding down in pitch on confirm (and back up on deselect) |
| Transitions (fade, sticker transition) | 100% | flixel's `TransitionFade` wipe (out and in, the region's size and direction) on every state switch that has one, with the original's skips (freeplay, pause, game over, stickers); camera fades into songs and the attract video; the sticker transition; the rank-up fade; `CharacterUnlockState` after a week that unlocks a character |
| Game over screen | 100% | `GameOverSubState` with the player's script doing its part: death animations (Pico's can explosion in 2hot and the 1-in-4096 fakeout included), Nene's knife toss, camera, music and quotes from `getDeathQuote`, `startDeathMusic` / `playDeathQuote` / `mustNotExit`, the pre-transition delay, retry |
| Results screen | ~80% | The full results screen: score, tallies and clear percentage counting up, the rank and its music, and the player character's rank animations (scripted ones included); new highscores are saved |
| Credits | 100% | The base game builds its credits into `Funkin.exe`; setup recovers them from your own copy into `data/credits.json`. Consolas on Windows, Courier New (or the system's monospace font) on Linux |
| Mods (V-Slice / Polymod) | ~70% | Mods in the `mods` folder are layered over the assets in a load order you set in the launcher or the mods menu, with Polymod's JSON patches, and their `.hxc` scripts run through the interpreter. Many engine APIs are bound (tested with Indie Cross, Super Shaggy's Mix-Up, !Shaggy with the multikey addon, QT Rewired and Sonic Jam); mods that call ones that aren't yet log a warning for that call and carry on. Psych Engine mods can be converted (see *Mods*) |
| Chart editor | ~95% | V-Slice's chart editor with its menus, toolboxes and dialogs, playback, playtesting, `.fnfc` / JSON saving and the Legacy, osu!mania and StepMania importers. Opened from the debug menu or with 7 in a song. The other editors aren't ported |
| Story mode | 100% | The story menu, and each week played through in order with its cutscenes. Difficulties are the ones every song of the week has; Home / End jump to the first / last week and the mouse wheel scrolls; props hold their first frame until the beat; a week without props keeps the last ones. Each song keeps its own score as well as the week's; the next song picks the variation with the week's difficulty and starts with the camera where the last one left it; Eggnog ends with the lights going out. Botplay and practice runs don't save a week score |
| Dialogue, cutscenes, videos | 100% | Dialogue (with its own pause menu: Skip / Restart Dialogue), scripted in-engine cutscenes (Spaghetti's intro included, skippable with the cutscene key) and every base-game video (H.264, HEVC and VP9, in MP4 or MKV) play. Spaghetti's audio, which the base game keeps inside `Funkin.exe`, is extracted from your own copy on first launch |
| Script shaders | ~70% | The game's GLSL (and mods') is translated at runtime: `FlxRuntimeShader` and script classes extending it, `AdjustColorShader`, `DropShadowShader`, `RuntimeRainShader`, `SserafimShader`, `GaussianBlurShader`, `WiggleEffectRuntime`, `OverlayBlend`, `TextureSwap`, on sprites (`sprite.shader`) and as filters on camGame, camHUD and the whole game (`camera.filters`, `FlxG.game.setFilters`). `BlurFilter` is inert |
| Sound tray, debug display, screenshots, Discord presence | ~80% | |

## Known issues

- **Not ported:** shader filters on script-made cameras. (`BlurFilter` stays
  inert: the base game creates one but never applies it.)
- **Scripts and mods:** some engine APIs are still missing, so a few stage
  effects and mod features don't happen (each logs a warning). Starting a
  song part-way in (`--start`) can confuse scripts that expect to have seen
  the beginning; play from the start when testing cutscenes.
- **Psych Engine mods** run only after conversion, and only their songs,
  characters, stages, weeks and menu art carry over. Their Lua and HScript
  scripts, custom events and note types (Hurt Notes included) are left out,
  so mods that lean on scripts play plainly or look wrong. Characters and
  props are placed by converting Psych's positions; some may sit a little
  off.
- **Sonic Jam:** the ending credits' text doesn't show, and the intro screen
  and its main-menu pieces aren't done.
- **Recently added and only lightly tested:** the chart editor's file
  browsing and dropping, imports and playtest options; the launcher; the
  Psych converter; the Leather and Forever Engine HUDs; the Linux build; and
  gamepads (tested through the game's own input path, not yet with a
  physical controller).
- Discord Rich Presence needs your own Discord application id (see below).
- Linux: built on Ubuntu 26.04 (WSL) and only lightly tested.

## What's new in 0.4.0

A pre-release. Everything below is new since 0.3.1. The biggest additions are
the **chart editor**, the **launcher**, a **Psych Engine mod converter**, two
more optional engine HUDs, a large accuracy pass against the V-Slice source,
and frame-rate work in the menus.

### Chart editor

V-Slice's chart editor, ported. Open it from the **debug menu** (`` ` `` on
the main menu, then CHART EDITOR) or press **7** during a song to edit that
song.

- **Editing:** place, select, drag and stretch notes, holds and events on a
  snapped grid. Undo and redo, cut / copy / paste, mirror and flip, select
  all. The note snap, the stacked-note threshold (stacked notes are marked in
  red) and a note preview minimap.
- **Playback:** the instrumental and vocals, with a metronome and hitsounds,
  volume and speed sliders, vocal waveforms and the downscroll view.
  Player and opponent previews sing along. The theme music toggle.
- **Songs:** switch difficulties and variations or add new ones (Add / Clone /
  Move / Remove Difficulty, Add Variation). Edit the metadata, BPM and time
  changes, offsets and the freeplay preview.
- **Events:** event fields come from the base game's events and from script
  events (`extends SongEvent`). The event toolbox previews the ease.
- **Files:** charts save and load as `.fnfc` or as chart and metadata JSON,
  and a saved chart reloads identically. FNF Legacy (pre-Weekend 1
  `<song>.json`), osu!mania (`.osu`) and StepMania (`.sm` / `.ssc`) charts
  import. Files can be dropped on the window. Autosave backups, with a
  prompt to restore the latest one.
- **Welcome dialog and wizards:** recent charts, Create New, Create From Song.
  The new-chart wizards upload the instrumental and vocals, fill in the song
  metadata, or start from a chart file.
- **Toolboxes:** the Offsets toolbox with per-track waveforms you drag to set
  offsets, mute / solo and volume. The Freeplay toolbox with a preview region
  you select on the waveform, and Test Preview. The character icon selector,
  the user guide's hotkey table and the About box.
- **Playtest:** play the chart in a song and return with 7. Options: show the
  results screen (an edited chart's score isn't saved), turn the song's
  script off, and play with the editor's volumes. Pausing a playtest opens
  the chart editor's own pause menu (Resume, Restart Song, Return to Chart
  Editor).
- **Look and feel:** the menus, toolboxes and dialogs follow V-Slice's HaxeUI
  layouts (`data/ui/chart-editor`) item for item. The window title shows the
  file and an asterisk for unsaved changes, and the mouse cursor changes
  over notes and handles as in V-Slice. The opponent's waveform stays put
  when its health icon bops.
- A new **Change Character** event (`ChangeCharacter`: a slot and a
  character id) swaps a character mid-song. The Psych converter uses it.

### Launcher

- A launcher opens after first-run setup and on every normal start, before
  the game. It lists your mods: switch each on or off, **All on** / **All
  off**, and change the **load order**. Psych Engine mods are marked, with a
  pointer to the in-game converter.
- Change the game's settings before playing (volume, mute, global offset and
  the preferences). Point at a setting to see what it does; long
  descriptions wrap.
- Buttons to open the mods folder and the data folder, and **Erase saved
  data** (with a confirmation): scores, unlocks and favourites, settings and
  controls, the mod list and the chart editor's preferences and backups go
  back to new. The game files and the mods themselves are kept.
- **Skip the launcher next time** turns it off. The in-game Mods menu turns
  it back on. Enter plays, Esc quits. `RUSTED_MIC_NO_LAUNCHER=1` skips it
  for one run.

### Psych Engine mod converter

Psych Engine mods still don't run directly, but they can now be turned into
V-Slice mods that do. In the Mods menu, pick a Psych mod (one with a
`pack.json`) and press **C** (or the Convert button). It makes a new mod
folder, `<Mod> (V-Slice)`, next to the original and offers to delete the
original afterwards. The new mod lists what was left out in
`conversion-report.txt`.

- **Songs:** charts for every difficulty, in both Psych chart layouts (the
  old `{"song": ...}` one with `mustHitSection`, and Psych 1.0's
  `psych_v1`), plus `events.json`. BPM changes, the instrumental and vocals
  (split player / opponent vocals included), and the metadata.
- **Notes:** alt-animation sections and the Alt Animation note type become
  `alt` notes. Other note types keep their names. Hurt Notes are left out:
  the converted chart has no way to say "avoid this note" yet.
- **Events with a base-game equivalent:** Hey! (BF's hey, GF's cheer), Play
  Animation, Change Scroll Speed, Set GF Speed (`SetTargetBopSpeed`), Camera
  Follow Pos (camera focus) and Change Character (the new `ChangeCharacter`
  event). Section camera focus becomes `FocusCamera` events. Events that
  need scripts are counted in the report.
- **Characters:** Psych `characters/<id>.json` become V-Slice character data,
  with their health icons and vocals. Psych places a character by its top-left
  and V-Slice by its feet; the converted stage moves each slot to make up
  for the difference, and a character's position, scale and hitbox go into
  its animation offsets, so characters stand where Psych puts them.
- **Stages:** Psych stage JSON, Psych 1.0's stage `objects`, and the layout
  of a Lua stage. A Lua stage is read, not run: the sprite calls in its main
  chunk, `onCreate` and `onCreatePost` become props, and an animation played
  in `onBeatHit` makes that prop bop.
- **Story mode and menus:** story weeks become levels with their difficulties,
  menu characters (Psych's built-in ones mapped to the base game's) and
  titles. Songs without a week still get a hidden level for freeplay. The
  title girlfriend and logo, main menu buttons and menu music the mod
  replaces carry over.
- **Icons:** freeplay pixel icons for converted characters that have none,
  made by pixelating the first frame of their health icon. The mod's
  `pack.png` becomes its icon.
- Scripts (Lua or HScript), custom events and custom note types aren't
  converted.

### HUD options

- The two Psych options (time bar, health bar) are now one **Psych Engine
  HUD**, checked against Psych Engine 1.0.4: its time bar (which moves the
  arrows to Psych's position), its health bar in the characters' colours,
  the score line, the BOTPLAY text, strum positions, the arrows' fade-in,
  the icon bop and placement, and rating popups.
- New **Leather Engine HUD:** its time bar with the song's name and time left,
  "Score ~ Misses ~ Accuracy ~ rank" under a health bar in the characters'
  colours, and a ratings count on the left.
- New **Forever Engine HUD:** "Score • Accuracy • Combo Breaks • Rank" under
  its health bar, the song title at the top, "[AUTOPLAY]", and Forever's arrow
  placement, fade-in and rating popups. Its top-right engine mark reads
  "RUSTED MIC v0.4.0".
- Only one engine HUD can be on; the others are greyed out in Options and the
  launcher. When a song's scripts draw their own health bar or move the
  strumlines, that part of the HUD stays off for the song, as before.

### Base game

- **Freeplay:** the letter sort (Q / E) and favourites (F), rank badges and
  the rank animation after a better result (with the DJ's fist pump),
  difficulty dots, the instrumental picker, the NEW badge (`isSongNew` in
  song scripts), album OST names, the DJ's AFK, TV and new-unlock
  animations, held Up / Down and the mouse wheel. The DJ's own script runs
  (Boyfriend's TV channel-surfing and its sounds), modules and the DJ get the
  freeplay script events, and the badges and hearts have their glow.
  Freeplay lists every difficulty the songs have, mods' included.
- **Backing cards** run from the game's own card scripts (and a mod's
  `BackingCard` scripts): Boyfriend's scrolling texts (`BGScrollingText`),
  Pico's weapon loops and each card's confirm animation.
- **Character select:** the nametag's mosaic on switching, and the music
  winding down in pitch on confirm (and back up on deselect).
- **Unlocks:** the playable characters' scripts decide who is unlocked
  (`isUnlocked`: Pico after beating Weekend 1). A week that unlocks one ends
  on the "You can now play as" screen (`CharacterUnlockState`). **Clear Save
  Data** now clears scores and progress too, so the new-character intro and
  the first character select visit play again.
- **Story mode:** matches V-Slice in the menu and across a week: Home / End
  jump to the first / last week, the mouse wheel scrolls, props hold their
  first frame until the beat, and a week without props keeps the last ones.
  Each song keeps its own score as well as the week's; the next song picks
  the variation with the week's difficulty and starts with the camera where
  the last one left it; Eggnog ends with the lights going out. Botplay and
  practice runs don't save a week score. Levels go through `Level` and level
  scripts (`getSongs`, `getTitle`, `getSongDisplayNames`, `isVisible`,
  `isUnlocked`, `getDifficulties`).
- **Song events** follow V-Slice's rules: scripts see `onSongEvent` first and
  can cancel it, a scripted event of the same id replaces the built-in one,
  events over a second late are dropped unless they set `processOldEvents`,
  an unknown ease does nothing, `SetTargetBopSpeed` is added, and a forced
  `PlayAnimation` brings a muted Boyfriend's voice back for that animation.
  A new Scroll Speed event finishes the last one first.
- **Weekend 1:** 2hot's ending cutscene and video play again and lead into
  Blazin in story mode; the week used to stop there. Philly Streets' rain
  starts light and builds up over the song again. Blazin's lightning strikes
  every 7–15 seconds as in the original, instead of constantly at high frame
  rates (`FlxG.elapsed` now reports the real frame time).
- **Game over:** run by the player character's script as in the original
  (`GameOverSubState.instance`, `getDeathQuote`, `getDeathCameraOffsets`,
  `getDeathPreTransitionDelay`), so Pico's can explosion in 2hot and the
  1-in-4096 fakeout death play, and Pico's death has Nene. Stress's death
  quotes play. The hand-written per-character hooks are gone.
- **Dialogue:** pausing during a conversation offers Skip Dialogue and
  Restart Dialogue, and its music picks up where it was after the pause
  music. Portraits and boxes move by their animation offsets as in the
  original (Senpai's angry portrait in Roses). Scripts can pause, resume and
  restart video cutscenes.
- **Stages and characters:** Stress's Pico speaker and running tankmen follow
  the `picospeaker` chart (`currentSong.getDifficulty`, group `recycle`,
  `FlxFlicker`, `FlxSort`), and run, die and vanish as they should.
  `onGameOver` reaches the stage and characters (the rain and rim light come
  off over the game over screen). Monster's hat layers hide through
  `onSymbolCreate`; Philly's cars pause their tweens; Pico's gun-cock ghost
  shows; characters get `onAnimationFrame`. Nene's A-Bot in the dark (Erect)
  Spookeez / South uses `TextureSwap`. The pixel A-Bot's visualizer runs and
  its eyes no longer glitch. Pico holding Nene's up and down poses play
  (atlas labels with a trailing space now match).
- **Notes and scoring:** note events carry their real values (`healthChange`,
  `score`, `isComboBreak`, `comboCount`, `hitDiff`, `playSound`) and scoring
  happens after them, so a script can change or cancel a hit, miss, hold
  drop or ghost miss. `onNoteHoldDrop` is sent. Ghost misses don't break the
  combo, botplay hits don't splash, and opponent / botplay hits are
  `'perfect'`.
- **Characters:** GF plays her `drop` animations when a combo breaks, and
  characters go straight back to idle after an `-end`, combo or drop
  animation. BF's sing timer only holds through sustains in botplay.
- **Less hand-written game code:** A-Bot runs only from its script, the pause
  music takes only the player's suffix, and the results screen takes its
  sticker pack from the song script (`getStickerPackId`).
- **Transitions:** the screen wipe runs the way flixel's does (down to cover,
  on down to reveal, a gradient edge 1.4 screens tall), on title → main menu,
  main menu → title, the attract video both ways and Clear Save Data, with
  the original's skips. Story mode holds black for the menu's wipe before a
  song.
- **Animate atlases:** symbols' blend modes (add, multiply, screen,
  subtract) and colour effects (brightness, tint, advanced), so the
  new-unlock glow draws right. Sprites with `antialiasing = false` draw crisp
  everywhere.
- **Audio:** losing window focus now holds every sound where it is (the pause
  music included) instead of only muting it.
- **Debug menu** (`` ` `` on the main menu): V-Slice's `DebugMenuSubState`.
  The chart editor is its only working entry; the other editors aren't
  ported.
- The Rusted Mic logo's microphone handle is no longer clipped.

### Scripts and mods

- **Scripts read the real `Preferences`** (downscroll, middlescroll, flashing
  lights, camera zooms, subtitles). Script classes extending a group update
  each frame, fixed-size groups recycle like flixel's, and killed script
  sprites stop updating.
- **Indie Cross:** shader filters on camHUD and the whole game
  (`FlxG.game.setFilters`, `filtersEnabled`), a shaken HUD (`camHUD.shake`),
  `camGame.visible`, stage `cameraZoom`. Characters a script fetches can take
  over a slot (`addCharacter(char, BF)`) and bring their health icon.
  `healthBarBG.loadGraphic` and `healthBar.barWidth` for custom health bars
  (the Sans and Cuphead bars), image bars (`createImageBar`), `loadGraphic`
  from a video frame, `overlaps`, `canPlayOtherAnims`, `animation.callback`,
  group `scrollFactor`, event `stopPropagation`, scripted credits
  (`CreditsDataHandler.CREDITS_DATA`). Multi-sparrow characters take their
  width from their sheet's first frame, as V-Slice does, so mod camera
  offsets line up. The Snake Eyes stage draws fully.
- **Modcharts (Super Shaggy's Mix-Up):** receptors take their own `scale` and
  `angle`, notes their `angle` and `visible`, hold trails `visible`;
  `FlxG.signals.preUpdate` / `postUpdate`, strumline `isDownscroll` /
  `scrollSpeed`, `Conductor.instance.getTimeWithDelta()`.
- **Multikey (1 to 18 lanes):** mods built on
  [FNF-Vslice-Multikey](https://github.com/TheZoroForce240/FNF-Vslice-Multikey)
  (e.g. !Shaggy's 6- and 9-key charts) run with the addon installed as a mod,
  its scripts unchanged. The engine supplies what they use: scripted note
  styles (`extends NoteStyle`) and strumlines (`ScriptedStrumline`),
  `Strumline.KEY_COUNT`, `FlxG.signals.preStateCreate`, `onKeyDownPrecise` /
  `onKeyUpPrecise`, `getNotesMayHit` / `goodNoteHit` / `ghostNoteMiss`,
  `applyNoteData`, `setUVTData` hold columns, scripted note splashes, `Json`,
  `DataAssets`, `ModStore`, `VersionUtil` and `AnimationDataUtil`. Note
  events carry the chart's real column, so the addon picks the right singer.
  Hold covers show on four-lane charts only.
- **QT Rewired:** Go Go Go continues into the song after its story intro
  (`isInCountdown = true`, `Countdown.stopCountdown()`), and its script runs
  in full: `SongSequence`, `Paths.srt` and script subtitles, sprite `origin`,
  and Conductor beat / step timing (which also fixes a white flash that
  never faded).
- **Sonic Jam** runs every song without script errors: taunts
  (`shouldAlternate`, the song score and note data shared with scripts),
  Polymod JSON patch files (`_merge` with groups), `haxe.io.Path`,
  iterators, `FlxFramesCollection`, tween managers
  (`FlxTween.globalManager`), sprite acceleration, gamepad and touch stubs,
  the Conductor's measure fields, script sub-states and states
  (`ScriptedMusicBeatSubState`, `openSubState`, `switchState`),
  `PolymodHandler` metadata, `PlayerRegistry` owner ids, the chart's notes
  and events in `onSongLoaded` / `getDifficulty`, `Paths.json` / `txt` /
  `xml`, JPEG images, `Save.getLevelScore`, the week's tallies
  (`Highscore.talliesLevel`, `Scoring.tallyCompletion`),
  `FunkinSound.playOnce` returning the sound, the stage's
  `_data.characters`, and character `setScale` / `getBaseScale`. Script
  sub-states draw over everything in the song, so a mod's credits show.
- The Mods menu and the launcher share the mod list; leaving either with a
  different set or order still restarts the game.

### Performance and rendering

- **Windows uses Direct3D 12** instead of Vulkan (set `WGPU_BACKEND` to pick
  another). This fixed heavy flickering in a window with an unlimited frame
  rate.
- **Fullscreen with VSync off** now uses the Immediate present mode on
  Direct3D 12: the title screen goes from a cap around 480 FPS to about
  2,600 FPS fullscreen, and Stress to about 2,180.
- **Freeplay** draws only the capsules on screen, and text is drawn from
  shared glyph atlas pages instead of one texture per letter: 334 → 1,303 FPS
  on the test PC (and about twice the original's frame rate in the audit
  below).
- **VSync off** lets the swapchain queue two frames instead of one: about
  +12% on the title screen and main menu.
- A **performance audit** against the original game, with 11 scenarios, is
  at the end of this README.

### Housekeeping

- `.gitattributes` marks the vendored libde265 as vendored, so GitHub leaves
  it out of the language stats.
- New environment variables: `RUSTED_MIC_NO_LAUNCHER` (skip the launcher)
  and `RUSTED_MIC_MODS_DIR` (use another mods folder).

## What's new in 0.3.1

Rounds off several areas to 100% (see *How much is ported*).

- **Gamepads** (gilrs): menus, gameplay and rebinding, with the original's
  default buttons, and a Keyboard / Gamepad bar in Options → Controls.
- **HUD:** the score text spaced like the original's bitmap font; note-style
  offsets on ratings, combo numbers and countdown sprites; `onCountdownStep` /
  `onCountdownEnd` for scripts (cancellable); health icon `bopEvery` /
  `bopAngle`, tall icons, and the 9 key's old Boyfriend icon.
- **Notes:** bad and shit hits stay on screen, half see-through and
  desaturated; the arrows fade in at the start; restarting from the pause
  menu sends the notes away and back in.
- **Title and main menu:** hue shift on Left / Right, the cheat code, the Y-key
  window wiggle, the attract trailers after 37.5 s, the version watermark and
  the original exit timing.
- **Credits:** Consolas on Windows, a monospace system font on Linux.

## What's new in 0.3.0

A pre-release. Everything below is new since 0.2.0.

### Scripting and mods
- **An `.hxc` interpreter** (`crates/funkin-script`): a lexer, parser and
  tree-walking evaluator for HScript as Polymod accepts it, with `#if` defines,
  string interpolation, enums, closures, `switch` patterns and scripted classes
  that extend engine classes (`Stage`, `Song`, `BaseCharacter`, `FunkinSprite`,
  `Module`, `DialogueBox`, ...). The base game's stage, song, character,
  note-kind, module and player scripts now run as written instead of being
  hand-ported, and so do mods'.
- **A Haxe/Flixel/V-Slice API for scripts**: `PlayState.instance`, stages and
  their props, characters, sprites and sprite groups, `FlxText`, `FlxTween`
  and `FlxEase`, `FlxTimer`, sounds and music, cameras (including extra
  `FlxCamera`s, shakes, flashes and fades), `FlxBar`, strumlines, notes and
  holds (positions, alpha, scale, cameras), the health bar and icons, the
  conductor, song events, `Countdown.skipCountdown`, Polymod reflection
  (`scriptCall` / `scriptGet` / `scriptSet`), colour transforms and more.
  APIs that aren't bound yet resolve to inert stand-ins and log one warning,
  so a script keeps running.
- **Mods folder**: V-Slice / Polymod mods (folders with `_polymod_meta.json`)
  in `mods/` next to the executable are layered over the game's assets:
  their files replace or add to the base game's, and their scripts load with
  the game's own. Psych Engine packs are listed but can't load.
- **Mods menu** (Tab on the main menu): every mod with its icon and metadata
  (title, author, version, API version, license, contributors, description).
  Space or the switch turns a mod on or off. **Load order**: `[` / `]`
  (or Page Up / Page Down, or the buttons in the details panel) move a mod
  earlier or later; later mods override earlier ones. Each tile shows its
  place (#1, #2, ...). Both are saved in `mods.json` in the data folder.
  **Leaving the menu with a different set of mods, or a different order,
  restarts the game** so everything loads with the new set.
- Tested with large script-driven mods (QT, the Silly Billy V-Slice port and
  others): custom health bars and icons, extra cameras, moving and fading
  strumlines, mid-song character changes, video cutscenes and lyrics.

### Story mode, cutscenes and video
- **Story mode**: the story menu (level titles, props bopping to the music,
  difficulty picker, track list), each week played through in order, and the
  week's score saved.
- **Dialogue**: Week 6's dialogue boxes, portraits and typing text
  (`Conversation`, `DialogueBox`, `Speaker`), scriptable as in the original.
- **Scripted cutscenes** in the engine (Spaghetti's intro, Weekend 1, Week 7
  and others), skippable with the cutscene key.
- **Video cutscenes**: every base-game video plays, all decoders built in
  (H.264 via OpenH264, HEVC via libde265, VP9 via rusty_vp9; MP4 and MKV;
  AAC and Vorbis audio). Scripts get `FunkinVideoSprite` / `FlxVideoSprite`
  with their signals, pausing, volume and seeking.
- **Pausing a video** opens the cutscene pause menu (Resume, Skip Cutscene,
  Restart Cutscene, Exit to Menu), as in V-Slice. The video's sound pauses
  with it, a restarted video no longer leaves the old copy's sound playing,
  and a song held by a cutscene stays held when you resume.
- Spaghetti's songs, which the base game keeps inside `Funkin.exe`, are
  recovered from your own copy on first launch.

### Gameplay and HUD
- **Note splashes** on sick hits (botplay included), from the note style's
  own splash data: random variants, slightly varied speed, at most six at a
  time, and the pixel style's screen blend.
- **Hold covers** while a sustain is held.
- **Animated health icons**: icons with an `icon-<id>.xml` play their idle,
  winning and losing animations (and the transitions between them, when
  present). Mid-song icon changes (`SetHealthIcon`) work.
- Characters' `idleSuffix`, `onAnimationFinished`, and a movable
  `cameraFocusPoint`, so character scripts can swap idles and shift the camera
  (Silly Billy's shrink scene).
- Sprites placed inside an Adobe Animate atlas symbol (lip sync in Spaghetti)
  are positioned exactly as flixel-animate does, including mirrored symbols.
- GF's combo reactions, Pico's game over deaths from the playable characters'
  scripts, sticker transitions, camera fades, `FlxTiledSprite` and backdrops.

### Menus
- **Character select** (Tab in freeplay): the grid, locks and unlock
  animations, both characters and their partners, Nene's speaker visualizer,
  the first-visit lights video. Playing as **Pico** in freeplay, with his DJ,
  card and note style.
- **Freeplay**: album art and difficulty stars, saved scores and clear
  percentages.
- **Results screen**: ported in full (see the table above).
- **Credits**: recovered from your `Funkin.exe` by setup.

### Graphics
- **Script shaders**: the game's and mods' GLSL is translated at runtime for
  sprites and camera filters (see the table above). New blend mode: screen.
- **Antialiasing** option: off draws everything nearest-neighbour, menus
  included, and applies at once.

### Options
- **Note Splashes** (on by default) and **Antialiasing** (on by default).
- Middlescroll, Hide Opponent Notes, Ghost Tapping and the Psych Engine time
  bar and health bar (from 0.2.0) are unchanged.

### Platforms and builds
- **Linux** builds (x86_64), from the same code: cpal/ALSA audio, winit with
  X11 and Wayland, GTK folder picker for setup.
- The game's data folder is `~/.local/share/Rusted Mic` on Linux.
- Releases contain an empty `mods` folder with a `README.txt` explaining how
  to install mods.

### Fixes
- Pausing and skipping the Weekend 1 intro video: no leftover sound after a
  restart, no black screen after a skip, and Pico no longer misses notes in
  the in-level cutscene after a skip.
- Strumline positions are published to scripts before `onCountdownStart`, so
  scripts that remember them get real values.
- Many smaller script-compatibility fixes found while running mods.

## Download and run

1. Download the archive for your system from the latest release and unpack it
   into its own folder:
   - Windows: `RustedMic-0.4.0-windows-x64.zip` (`RustedMic.exe`).
   - Linux: `RustedMic-0.4.0-linux-x64.tar.gz` (`RustedMic`). It needs ALSA,
     GTK 3 and libudev at run time (present on most desktops), X11 or Wayland, and
     glibc 2.43 or newer (Ubuntu 26.04 or a similarly recent distro). On an
     older distro, build from source (see *Building (Linux)*).
2. Run it. The setup screen scans for your Friday Night Funkin' installation, or
   lets you browse to it. It packs the assets into `assets.pak` (about 800 MB)
   next to the executable. This happens once.
   The launcher opens next: turn mods on or off, change settings, then press
   Play (or Enter). Tick "Skip the launcher next time" to go straight to the
   game from then on.
3. Play. Controls: WASD or arrow keys by default, or a gamepad's d-pad, sticks
   and face buttons (rebind either under Options → Controls).
4. Optional: put mods in the `mods` folder (see `mods/README.txt` and *Mods*
   below).

## Mods

Rusted Mic loads V-Slice (Polymod) mods, the kind made for the official game
0.5 and later. Each mod is a folder with a `_polymod_meta.json` inside; put it
in the `mods` folder next to the executable, so it looks like
`mods/<Mod Name>/_polymod_meta.json`. Don't put the mod's zip there unpacked
one level too deep (`mods/<Mod Name>/<Mod Name>/...`).

- Mods are on when first found. The **launcher** lists them before the game
  starts: switch them on or off and set their load order there. In the game,
  the mods menu (**Tab on the main menu**) shows each mod's details, turns it
  on or off (**Space**) and sets its **load order** (**`[`** / **`]`**). When
  two mods change the same file, the later one in the order wins. Polymod's
  JSON patch files (`_merge`) are applied.
- Leaving the mods menu after changing the mod set or order **restarts the
  game**, so all songs, characters, stages and scripts load with it.
- Mod scripts (`.hxc`) run through the built-in interpreter, unchanged. When a
  mod uses an engine feature Rusted Mic doesn't have yet, that call does
  nothing and a warning goes to the log (run the game from a terminal with
  `RUST_LOG=warn` to see it); the rest of the mod keeps working.
- **Psych Engine mods** (a folder with `pack.json`, under `mods/`) can't run
  as they are, but can be **converted**: select one in the mods menu and
  press **C**. The converter writes a new V-Slice mod, `<Mod> (V-Slice)`,
  with the songs (charts, audio, events with a base-game equivalent),
  characters, stages (from Psych's stage JSON or the layout of its Lua
  stage), story weeks, menu art and freeplay pixel icons. It then offers to
  delete the original. Scripts, custom events and custom note types aren't
  converted; `conversion-report.txt` in the new mod lists what was left
  out. Converting again makes a new copy (`<Mod> (V-Slice 2)`) and leaves
  the earlier one alone.
- `RUSTED_MIC_MODS=FolderA,FolderB` loads only those folders and ignores the
  menu's settings (`none` loads no mods), and `RUSTED_MIC_MODS_DIR=<path>`
  reads mods from another folder. Meant for testing.

## Layout

```
crates/
  funkin-core/     engine-independent logic (no I/O except reading game files)
    vfs.rs         asset pack format + virtual file layer (pack first, then disk)
    constants.rs   ← util/Constants.hx
    conductor.rs   ← Conductor.hx (BPM / time-signature changes, step/beat/measure)
    scoring.rs     ← play/scoring/Scoring.hx (PBOT1, Week7, Legacy), ranks, tallies
    song/          ← data/song/SongData.hx, SongRegistry.hx, play/song/Song.hx (voice resolution)
      fnfc.rs      ← .fnfc chart files (ChartManifestData, the editor's import/export)
      importer.rs  ← data/song/importer: FNF Legacy, osu!mania, StepMania
    editor/        ← ui/debug/charting: the chart editor's document, commands (undo/redo), snapping
    play/          ← PlayState.hx input queue + processNotes, Strumline.hx, GRhythmUtil.hx
    stage.rs       ← data/stage/StageData.hx, data/character/CharacterData.hx
    camera.rs      ← PlayState camera (follow, zoom, bops) + FlxEase
    state.rs       ← state flow: Setup → Title → Menus → Play → GameOver/Results
  funkin-assets/   first-boot importer (optional, removable)
    detect.rs      scan Steam libraries (registry + libraryfolders.vdf), itch, Program Files, ...
    validate.rs    check exe, assets/ layout, parsable 2.x song data, audio presence
    import.rs      pack assets/ (+ the exe's embedded fonts) → assets.pak next to the exe
    marker.rs      finds and mounts assets.pak on boot; install.json for older/reference imports
  funkin-script/   the .hxc (HScript) interpreter: lexer, parser, evaluator, Haxe built-ins
  funkin-game/     the `RustedMic` binary (package `rusted-mic`)
    app.rs         winit event loop; Setup → Launcher → Title → Menus → Play → Results / Game Over
    gfx/           wgpu sprite batcher, Sparrow + Adobe Animate atlas loaders, shaders, TTF glyph atlas
    actor.rs       ← FlxSprite/Bopper: animations, offsets, hitbox placement, dancing
    world.rs       ← Stage.hx, BaseCharacter.hx, camera song events
    play.rs        gameplay screen: strumlines, notes, holds, countdown, popups, health bar, engine HUDs
    scripting.rs   the engine API scripts see (PlayState, flixel, V-Slice classes)
    menus/         title, main menu, story, freeplay (+ backing cards), character select, options,
                   mods, credits, debug menu, the character unlock screen
    fdj_host.rs    the freeplay DJ as scripts see it (BaseFreeplayDJ)
    marquee.rs     ← BGScrollingText (freeplay's scrolling card text)
    chart_editor/  ← ChartEditorState and its HaxeUI menus, toolboxes and dialogs
    psych/         Psych Engine mod → V-Slice mod converter
    launcher.rs    the pre-game launcher: mods, settings, folders, erase saved data
    audio.rs       cpal mixer + OGG decoding, sample-accurate song clock
    video.rs       MP4/MKV cutscenes: OpenH264, libde265 and rusty_vp9 video; Symphonia AAC, lewton Vorbis
    save.rs        ← Save.hx: progress kept in save.json
    setup_screen.rs  first-run screen: pick the game folder, pack with a progress bar
    logo.rs        the Rusted Mic logo, painted in code (no image files)
  de265-sys/       libde265 1.0.16, vendored and compiled with `cc` (no CMake)
```

## Building (Windows 11)

Prerequisites: [rustup](https://rustup.rs) and the *Visual Studio Build Tools*
with the "Desktop development with C++" workload (provides the MSVC linker).

```powershell
cargo build --release
cargo test
```

The C runtime is linked statically (`.cargo/config.toml`), so the resulting
`target\release\RustedMic.exe` runs without the VC++ redistributable.

## Building (Linux)

Needs a C/C++ compiler (OpenH264 and libde265 are compiled from source), `pkg-config`, and the
ALSA, GTK 3 and libudev development packages (for audio, the folder picker and gamepads), e.g. on
Debian/Ubuntu `sudo apt install build-essential pkg-config libasound2-dev libgtk-3-dev libudev-dev`.

```sh
cargo build --release
```

The binary is `target/release/RustedMic`.

## Using it

```powershell
RustedMic                             # open the game (setup first if needed, then the launcher)
RustedMic play bopeebo hard           # jump straight into a song (add --botplay to watch)
RustedMic play 2hot hard --story      # play as story mode: cutscenes, then the rest of the song's week
RustedMic play 2hot hard --start 110  # start 110 s in (no countdown or opening cutscene)
RustedMic setup                       # command-line setup: scan for an installation, or browse
RustedMic setup --path "D:\Games\Funkin" --reference   # read in place, no copy
RustedMic songs                       # list songs and story levels
RustedMic simulate bopeebo hard       # run a chart through the real judgement logic
RustedMic reset                       # forget the import
RustedMic logo out.png                # write the logo to a PNG
RustedMic logo --square icon.png      # 1024x1024 logo for Discord's Rich Presence art
RustedMic --skip-launcher             # open the game without the launcher this time
```

`play` never shows the launcher. Setting `RUSTED_MIC_NO_LAUNCHER=1` skips it as
well. Turn it back on for good from the mods menu in the game.

### Settings

Options (main menu → Options) has Preferences, Controls, Lag Adjustment and
Clear Save Data, as in the original, plus new preferences: **Middlescroll**
(your strumline centred, the opponent's split to the sides), **Hide Opponent
Notes**, **Ghost Tapping** (key presses with no note aren't penalized), and
the **Psych Engine HUD** (Psych's time bar, which also moves the arrows to
Psych's position, and its health bar in the characters' colours) or the
**Leather Engine HUD** (its time bar with the song's name and time left,
"Score ~ Misses ~ Accuracy ~ rank" under a health bar in the characters'
colours, and a ratings count on the left) or the **Forever Engine HUD**
("Score • Accuracy • Combo Breaks • Rank" under its health bar, the song title
and engine mark at the top, "[AUTOPLAY]", and Forever's arrow placement and
rating popups). Only one of the HUDs can be on; the others are greyed out.
When a song's scripts draw their own health bar or move the strumlines, that
part of the HUD stays off for the song. All of
these are off by default. The launcher has the same settings, plus volume,
mute and the global offset, so they can be changed before the game starts.
**Note Splashes** (splashes on sick hits) and **Antialiasing** (smooth
graphics; off draws everything nearest-neighbour) are on by default. Everything is saved to `settings.json` in the data folder: `%LOCALAPPDATA%\Rusted Mic` on Windows, `~/.local/share/Rusted Mic` on Linux. Progress (scores, characters seen in character select) goes to `save.json` next to it, and the mods menu's and the launcher's choices to `mods.json`. The launcher's "Erase saved data" removes `save.json`, `settings.json`, `mods.json`, the mod options and the chart editor's preferences and autosave backups; the game files and the mods themselves are kept.

Default hotkeys (all rebindable): F11 fullscreen, F3 screenshot (saved to
`screenshots\` next to the exe; click the preview to open the folder), `-`/`=`/`0`
volume down/up/mute, F6 cycles the debug display, P/Enter/Esc pause, R resets.
Pressing `-` and `=` together toggles botplay (for the current song and the
next ones; the `--botplay` command-line flag still starts with it on).
`` ` `` on the main menu opens the debug menu (the chart editor), and 7 during a
song opens the chart editor on that song.

### Discord Rich Presence

Discord shows an application's name and art, so presence needs your own
Discord application:
1. In the Discord Developer Portal, create an application named **Rusted Mic**.
2. Under Rich Presence → Art Assets, upload `RustedMic logo --square icon.png`'s
   output with the name `logo`.
3. Put the application id in `settings.json` as `"discord_app_id": "<id>"` (or
   set `RUSTED_MIC_DISCORD_APP_ID`).

With Discord running, your profile then shows "Playing Rusted Mic" with the
logo, the song and difficulty, and the elapsed time. Turn it off with the
Discord RPC preference.

### The asset pack

Setup reads every file in the game's `assets` folder, plus the fonts embedded in
`Funkin.exe`, into a single `assets.pak` next to `RustedMic.exe`. Text files
(JSON, XML, scripts) are zstd-compressed; audio, images and video are already
compressed and are stored untouched, so nothing loses quality. Reading from one
file is at least as fast as loose files (no per-file open or virus-scan cost).
Delete `assets.pak` to run setup again. The pack holds the game's assets, so
keep it out of version control and don't share it.

The data directory can be overridden with `RUSTED_MIC_DATA_DIR`.

### Removing the importer

Build with `cargo build --no-default-features`. The `funkin-assets` crate is then
not compiled at all, and you pass `--assets <game>\assets` yourself.

## Accuracy notes

Ported faithfully: PBOT1 scoring curve and windows, health values, combo rules,
hold note bonus and drop penalties, ghost-miss penalties (ghost tapping is
**off** by default, matching desktop builds), rank thresholds, time-change math, and voice
file resolution, including its quirks.

Deliberate differences, all aimed at determinism (see `play/mod.rs`):
- Inputs carry their own song timestamp instead of "frame time minus measured latency".
- Hit windows are refreshed before the input queue runs, so judgement doesn't depend on frame rate.

Controls: WASD or arrow keys by default, or a gamepad; rebind them under Options → Controls.

See *Known issues* above for what is not yet ported.

## Performance audit

This compares the original game (Friday Night Funkin' **v0.8.6**, Windows release)
with Rusted Mic as it stood on 2026-12-06, the code released as 0.4.0 (measured
before the fullscreen present-mode change noted below, including the other fixes in the notes). Both ran uncapped on the same PC with the
same settings. There are 11 scenarios, each run 3 times on each game. All tables come from one interleaved pass of
both games on the afternoon of 2026-12-06, after the last Rusted Mic change (swapchain frame latency 2).
A morning pass, before the fixes, is summarised under *Earlier pass and the slow PC state*.

### Summary

| | Rusted Mic vs the original |
|---|---|
| **Gameplay, avg FPS** | **Faster in every song**: Week 7 Stress +98%, Blazin +95%, Spooky Erect +59%, Bopeebo +46%, story cutscene +38%, Tankman Erect +33%. Pause menu +63%, results +29%. |
| **Menus, avg FPS** | **Freeplay +95%** (2851 vs 1459 FPS). Title +6%; **main menu −4%**, the only scene where the original is ahead. |
| **1% / 0.1% lows** | The 0.1% low is higher on Rusted Mic in all 11 scenes: ≈730–1110 FPS against ≈590–730 on the original, which drops to ≈190–210 FPS in Blazin, Stress and the story cutscene (5 ms frames). The 1% low is higher in 8 scenes and within 3% in the other three (Bopeebo, story cutscene, results). |
| **Start-up** | Launch to first title-screen frame takes **0.44 s vs 6.32 s**. |
| **Song loads** | 4–41% faster (0.31–1.26 s vs 0.45–1.44 s). |
| **RAM** | Working set is lower everywhere: −18% to −51% in songs, −20% to −46% in menus and results. Private bytes are lower in songs, results and pause (−18% to −44%), about equal in freeplay and on the title screen, and higher on the main menu (858 vs 685 MB). |
| **CPU / GPU** | Uncapped, Rusted Mic keeps one core busy (94–99% of a core, ~12% of the machine). The original uses 164–185% of a core (~21–23% of the machine): its main thread plus other threads. The GPU's 3D engine sits at 16–42%. Each frame is CPU-bound on both. |

Median frame time (p50) shows each engine's own cost per frame: in Stress it is 0.28 ms vs 0.57 ms, in Blazin
0.32 vs 0.62 ms, and in freeplay 0.33 vs 0.63 ms. In the title and main menu it is 0.22 vs 0.18–0.19 ms. That is
the one place the original's frame is cheaper.

### Test system and builds

- **PC**: AMD Ryzen 7 7800X3D (8 cores, SMT off, so 8 threads), 31 GB RAM, AMD Radeon RX 9070 XT
  (driver 32.0.32029.2010; the CPU's iGPU is also present but idle). One 2560×1440 240 Hz display.
  Windows 11 Pro 10.0.26300.
  GPU counters confirm both games rendered on the RX 9070 XT (same adapter LUID).
- **Original**: `Funkin.exe` v0.8.6. It renders with OpenFL/Lime on OpenGL, through hxcpp.
- **Rusted Mic**: the tree above, built with `cargo build --release` (thin LTO, 1 codegen unit). It renders with wgpu
  on DX12, using the `assets.pak` from `target\release`. With VSync Off the swapchain allows 2 queued frames
  (`desired_maximum_frame_latency` 2; see the title/main-menu note). The measured binary is that build plus a
  frame logger (below). Nothing else was changed.
- **Settings (matched)**: windowed 1280×720 (both default) and VSync **Off**.
  Unlocked framerate was **on** for both. Auto-pause was off, so focus changes can't pause a run.
  Debug display was off. All other options were at their defaults (downscroll off, flashing lights on, naughtyness on).
  Botplay was on for every song.
  - The original was set through its save (`%APPDATA%\FunkinCrew\Funkin1.sol`:
    `unlockedFramerate` true, `autoPause` false; `vsyncMode` was already `Off`). The save was backed up first and restored afterwards.
  - Rusted Mic used a scratch `RUSTED_MIC_DATA_DIR` with `settings.json` `{"vsync":"Off",
    "unlocked_framerate":true,"auto_pause":false,"show_launcher":false}`.
    It also had an empty `RUSTED_MIC_MODS_DIR`, `RUSTED_MIC_MODS=""` and `RUSTED_MIC_NO_LAUNCHER=1`.
    No mods were loaded in either game.
- **Uncapping**: in the original, *Unlocked Framerate* lets Flixel/Lime run without a frame-rate target, and VSync Off sets GL swap
  interval 0. In Rusted Mic, `unlocked_framerate` switches winit to `ControlFlow::Poll` (a redraw every loop),
  and VSync Off picks the Mailbox present mode (the measured build). Rusted Mic now prefers Immediate on Direct3D 12
  (see *Fullscreen* below). Windowed, the two measure the same.

### Method

- **Frame times.** Each game logs a timestamp at the top of every update loop, and frame time is the gap between two of them.
  - Rusted Mic: `Instant` at the start of `App::frame`, tagged with the scene (title, mainmenu, freeplay, play, pause, results).
    The `load_begin` mark sits in `start_song`. The log is written on quit to `RUSTED_MIC_FRAMELOG`.
    This logger is a scratch patch that is not in the repo.
  - Original: a temporary Polymod mod (one scripted `Module`). Its `onUpdate` pushes `haxe.Timer.stamp()` into an
    array. It also marks state and substate changes (`onStateChangeEnd`, `onSubStateOpenEnd`) and writes everything out
    with `FileUtil.writeStringToPath`.
  - Both log the loop cadence, which in steady state is the present interval. No external present tracer was used
    (PresentMon/ETW need admin rights, which this session didn't have).
- **Driving.** No mouse or keyboard automation of the desktop was used.
  - Rusted Mic used the CLI (`play <song> <diff> <variation> --botplay [--story] [--start s]`)
    and `RUSTED_MIC_DEV` steps (`press:ENTER@27`, `release:…`, `quit@…`).
  - The original's mod did the same from inside the game. It dispatches OpenFL `keyDown`/`keyUp` events to the stage,
    so they go through Flixel's normal input. It starts songs with `LoadingState.loadPlayState({... botPlayMode: true})`,
    setting `PlayStatePlaylist.isStoryMode` for the cutscene run.
  - Menu runs press the same keys at the same times on both: Enter at title+27 s, Down at +48 s, Enter at +49 s.
- **Measurement windows.** Each window is timed from the first frame of the scene:
  - title: 11–26 s (after the intro)
  - main menu: 3–18 s
  - freeplay: 5–20 s (idle on the first song, DJ animating)
  - songs: 6–36 s (30 s of play after the countdown)
  - pause: 2–12 s after opening it, 48–52 s into Bopeebo
  - story cutscene: 1–9 s (the `ughCutscene` video, story mode)
  - results: 3–18 s (Bopeebo started at 75.6 s, so it ends after ~6 s)
- **Metrics.**
  - Avg FPS = frames ÷ window time.
  - 1% / 0.1% low = 1000 ÷ the 99th / 99.9th percentile frame time.
  - p50/p99/p99.9/max are frame times in ms.
  - CPU % (of one core; ÷8 gives % of the machine), working set and private bytes come from `typeperf` 1 s samples
    of `\Process(<exe>)\…` inside the same window.
  - GPU 3D % is the sum of the process's `\GPU Engine(pid_…engtype_3D)` utilisation on the busiest adapter, and
    GPU dedicated MB comes from `\GPU Process Memory(pid_…)\Dedicated Usage`.
  - Start-up = launch to the first title-screen frame. Rusted Mic logs that frame itself. For the original, the mod
    retitles the window on that frame, and the window title was polled about every 10 ms.
  - Song load = song requested to first gameplay frame. That is `loadPlayState` (including its loading
    screen) to the first `PlayState` frame on the original, and `start_song` to the first play frame on Rusted Mic.
- **Runs.** 3 runs of every scenario on each game, interleaved, with which game went first alternating
  between scenarios. That is 8 launches per game per run, 48 launches in all, about 50 minutes. Tables show the mean of
  the 3 runs; avg FPS also gives the min–max range.
  - Before and after every Rusted Mic run the harness checked that `settings.json` still had debug display Off.
    The logger also marks any change to it.
  - Twice a real F6 key event (the debug display key) reached the Rusted Mic window during a run and turned the
    overlay on. Nothing in the harness sends F6. Both runs were discarded and repeated.

### Frame rate and frame times

| Scenario | Game | Avg FPS (min–max) | 1% low | 0.1% low | p50 ms | p99 ms | p99.9 ms | max ms |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| Title screen (after intro) | Original | 3676 (3635–3745) | 829 | 633 | 0.19 | 1.21 | 1.58 | 5.1 |
|  | Rusted Mic | 3883 (3876–3895) | 1080 | 882 | 0.22 | 0.93 | 1.13 | 1.5 |
| Main menu | Original | 4054 (4015–4126) | 890 | 683 | 0.18 | 1.12 | 1.47 | 5.0 |
|  | Rusted Mic | 3885 (3857–3938) | 1157 | 889 | 0.22 | 0.87 | 1.12 | 2.5 |
| Freeplay (idle, DJ) | Original | 1459 (1446–1466) | 833 | 644 | 0.63 | 1.20 | 1.56 | 6.9 |
|  | Rusted Mic | 2851 (2847–2857) | 1516 | 1111 | 0.33 | 0.66 | 0.90 | 1.6 |
| Week 1: Bopeebo (Hard) | Original | 2358 (2357–2361) | 1141 | 698 | 0.39 | 0.88 | 1.43 | 6.3 |
|  | Rusted Mic | 3433 (3402–3480) | 1134 | 890 | 0.25 | 0.88 | 1.12 | 2.0 |
| Pause menu (over Bopeebo) | Original | 2142 (2139–2146) | 1010 | 729 | 0.43 | 1.00 | 1.39 | 5.5 |
|  | Rusted Mic | 3489 (3365–3570) | 1395 | 1086 | 0.26 | 0.73 | 0.94 | 1.5 |
| Tankman Erect: Ugh (Erect) | Original | 2240 (2231–2252) | 1129 | 707 | 0.41 | 0.89 | 1.42 | 6.5 |
|  | Rusted Mic | 2981 (2955–3000) | 1208 | 919 | 0.30 | 0.83 | 1.09 | 2.0 |
| Philly Blazin': Blazin | Original | 1463 (1458–1466) | 697 | 190 | 0.62 | 1.45 | 5.26 | 17.6 |
|  | Rusted Mic | 2855 (2769–2907) | 1443 | 1052 | 0.32 | 0.70 | 0.97 | 23.1 |
| Spooky Erect (rain): Spookeez (Erect) | Original | 1939 (1936–1942) | 930 | 589 | 0.47 | 1.09 | 1.72 | 14.2 |
|  | Rusted Mic | 3088 (3046–3151) | 1172 | 895 | 0.29 | 0.85 | 1.12 | 10.8 |
| Week 7: Stress (Hard) | Original | 1627 (1611–1645) | 816 | 189 | 0.57 | 1.24 | 5.29 | 14.9 |
|  | Rusted Mic | 3219 (3090–3354) | 1307 | 1002 | 0.28 | 0.78 | 1.02 | 1.9 |
| Story cutscene: Ugh video | Original | 2373 (2357–2385) | 1007 | 207 | 0.36 | 0.99 | 4.84 | 64.0 |
|  | Rusted Mic | 3275 (3195–3422) | 981 | 727 | 0.25 | 1.03 | 1.41 | 18.2 |
| Results screen | Original | 2786 (2741–2813) | 1111 | 699 | 0.32 | 0.90 | 1.43 | 4.8 |
|  | Rusted Mic | 3591 (3563–3629) | 1101 | 885 | 0.24 | 0.91 | 1.13 | 1.9 |

### CPU, memory and GPU

| Scenario | Game | CPU % of one core | CPU % of machine | Working set MB | Private bytes MB | GPU 3D % | GPU dedicated MB |
|---|---|---:|---:|---:|---:|---:|---:|
| Title screen (after intro) | Original | 168 | 21.0 | 564 | 827 | 29 | 352 |
|  | Rusted Mic | 98 | 12.2 | 387 | 853 | 27 | 508 |
| Main menu | Original | 180 | 22.5 | 486 | 685 | 28 | 291 |
|  | Rusted Mic | 98 | 12.3 | 391 | 858 | 27 | 508 |
| Freeplay (idle, DJ) | Original | 170 | 21.2 | 593 | 912 | 16 | 362 |
|  | Rusted Mic | 98 | 12.3 | 439 | 907 | 31 | 508 |
| Week 1: Bopeebo (Hard) | Original | 183 | 22.8 | 623 | 1106 | 22 | 458 |
|  | Rusted Mic | 98 | 12.3 | 437 | 622 | 30 | 240 |
| Pause menu (over Bopeebo) | Original | 184 | 23.0 | 650 | 1128 | 23 | 459 |
|  | Rusted Mic | 99 | 12.4 | 462 | 660 | 35 | 240 |
| Tankman Erect: Ugh (Erect) | Original | 184 | 23.0 | 895 | 1626 | 18 | 682 |
|  | Rusted Mic | 98 | 12.3 | 441 | 1127 | 26 | 742 |
| Philly Blazin': Blazin | Original | 164 | 20.5 | 614 | 1060 | 19 | 416 |
|  | Rusted Mic | 99 | 12.4 | 406 | 842 | 42 | 473 |
| Spooky Erect (rain): Spookeez (Erect) | Original | 177 | 22.1 | 772 | 1430 | 21 | 617 |
|  | Rusted Mic | 98 | 12.3 | 634 | 1113 | 33 | 497 |
| Week 7: Stress (Hard) | Original | 169 | 21.1 | 1044 | 1900 | 20 | 830 |
|  | Rusted Mic | 99 | 12.3 | 662 | 1392 | 36 | 742 |
| Story cutscene: Ugh video | Original | 185 | 23.1 | 923 | 1702 | 32 | 694 |
|  | Rusted Mic | 94 | 11.7 | 698 | 1387 | 33 | 745 |
| Results screen | Original | 181 | 22.6 | 756 | 1430 | 29 | 588 |
|  | Rusted Mic | 98 | 12.2 | 409 | 838 | 30 | 496 |

Peak working set / private bytes over a whole run: Stress 1060 / 2092 MB (original) vs 868 / 1587 MB
(Rusted Mic). Story cutscene 931 / 1838 vs 742 / 1449 MB.

### Loading

| Load | Original | Rusted Mic |
|---|---:|---:|
| Launch → first title-screen frame | 6.32 s (6.31–6.33) | **0.44 s** (0.43–0.45) |
| Bopeebo: song request → first gameplay frame | 0.45 s | 0.43 s |
| Ugh (Erect, Tankman Erect stage) | 0.88 s | 0.56 s |
| Blazin | 0.53 s | 0.31 s |
| Spookeez (Erect) | 1.44 s | 1.26 s |
| Stress | 1.29 s | 0.81 s |
| Ugh in story mode (cutscene) | 1.11 s | 0.79 s |

### Per-scenario notes

- **Title / main menu.** These are the lightest scenes. The original spends 0.18–0.19 ms per frame and Rusted Mic
  0.22 ms, so the outcome turns on the fixed cost per frame. Rusted Mic is +6% on the title and −4% on the main menu,
  and has the better lows in both (0.1% low 882–889 vs 633–683 FPS).
  - **What costs the time:** instrumenting Rusted Mic showed that its frames are ~4–8 draw batches.
    Of ~0.45 ms per frame in the slow PC state, ~0.31 ms is the DXGI Present call itself, ~0.07 ms is wgpu
    encoding and submit, and the game's own update and draw take ~0.01 ms.
  - **What changed:** with VSync Off, `Gfx::set_vsync` (`gfx/mod.rs`) now sets the swapchain's
    `desired_maximum_frame_latency` to 2 instead of 1, so the CPU can queue one frame ahead of the GPU.
    It stays 1 with VSync On or Adaptive.
    That removes the CPU's wait on acquiring the next image (0.06 → 0.005 ms) and makes Present a little cheaper
    (0.34 → 0.31 ms).
  - **A/B of the change** (interleaved runs, title / main menu FPS):

    | Frame latency | Slow PC state | Fast PC state |
    |---|---|---|
    | 1 | ~1,840 / ~1,860 | ~3,300 |
    | 2 | ~2,210 / ~2,100 | ~3,700 (+12%) |
    | 3 | ~2,230 / ~2,270 | ~3,950 (+20%) |

  - **Why 2 and not 3:** latency 3 is faster again, but every queued frame is a frame of input-to-screen delay.
    In a rhythm game that matters more than the last few percent of uncapped FPS, so 2 was chosen.
  - **What didn't help:** the Immediate present mode (windowed), dropping `COPY_SRC` from the swapchain,
    `WGPU_BACKEND=gl` (~900 FPS), and Vulkan (slower).
  - **Fullscreen** (borderless, 2560×1440 at 240 Hz; not part of the audit's windowed runs). With Mailbox,
    Windows gives a fullscreen window the screen to itself and holds each frame until the next refresh. That capped
    the uncapped game at about 2 frames per refresh: ~480 FPS with frame latency 2, ~240 with latency 1.
    On Direct3D 12, VSync Off now uses Immediate (tearing allowed, like the original's GL swap interval 0).
    Fullscreen now reaches ~2,600 FPS on the title screen and ~2,180 in Week 7 Stress, against ~3,950 and ~3,330
    windowed. The rest of the gap is drawing at 2560×1440 instead of 1280×720. Windowed FPS is unchanged
    (3,944 vs 3,889). Other backends keep Mailbox first, because Immediate flickers in a window with Vulkan on some AMD drivers.
  - **Memory:** Rusted Mic still reserves more memory before any song is loaded: 853–858 MB private and 508 MB VRAM,
    against 685–827 MB and 291–352 MB. That is the up-front texture and pipeline setup. Its working set is 20–31% lower.
- **Freeplay.** +95% (2851 vs 1459 FPS, p50 0.33 vs 0.63 ms). Before two fixes it was Rusted Mic's one real
  regression: 334 FPS, 2.01 ms per frame, with the CPU flat out.
  - **Every capsule was drawn, on screen or not.** That was ~24 capsules with ~7 visible. `draw_main` in
    `menus/freeplay.rs` now culls the ones outside the camera, which cut ~3,900 draw batches per frame to ~990 and
    took it from ~340 to ~790 FPS on its own.
  - **Every TTF glyph was its own texture**, and the renderer batches by texture, so each letter was a separate draw.
    Each capsule draws its name 17 times (16 glow offsets plus the text). Glyphs are now packed into shared atlas pages
    (`gfx/ttf.rs`, using `Gfx::new_writable` / `Gfx::write_rgba`), so a run of text is one draw.
- **Week 1 (Bopeebo).** +46% avg FPS, p50 0.25 vs 0.39 ms. Working set −30% and private bytes −44%.
- **Pause menu.** +63%. Rusted Mic's private bytes rise only ~40 MB over the song.
- **Tankman Erect (Ugh Erect).** +33%. The biggest memory gap is here: working set 441 vs 895 MB, −51%.
- **Philly Blazin'.** +95% (p50 0.32 vs 0.62 ms), working set −34% and private bytes −21%.
  - Rusted Mic has only 2–3 frames over 5 ms per 30 s window (16–24 ms), most likely the lightning strikes. The original's 0.1% low
    is 190 FPS (p99.9 5.3 ms) against Rusted Mic's 1052.
  - The first measurement had a Rusted Mic stutter: a 16–30 ms frame every 0.4–0.7 s, 0.1% low 52 FPS. It was caused
    by the `FlxG.elapsed` bug: scripts always read 1/60 s, so uncapped (over 1000 FPS) the stage script's 7–15 s
    lightning timer ran out far too often and each strike cost a hitch. `scripting.rs` now passes the real frame
    time, capped at 0.1 s as in Flixel.
- **Spooky Erect (rain).** +59%, with working set −18% and private bytes −22%.
- **Week 7 (Stress).** The biggest gain, +98% (p50 0.28 vs 0.57 ms). This is the heaviest atlas scene: the Animate-atlas
  Pico speaker and the tankmen crowd. Rusted Mic draws atlas symbols as batched quads, while the original probably does more
  work per symbol in Haxe every frame (not profiled). The original's 0.1% low is 189 FPS. Working set −37%.
- **Story cutscene (Ugh video).** +38%. Both decode the video smoothly. The original's 0.1% low is 207 FPS and its
  worst frame 64 ms (video start); Rusted Mic's are 727 FPS and 18 ms.
- **Results.** +29% avg FPS, working set −46% and private bytes −41%.

### Earlier pass and the slow PC state

The PC ran in two states on 2026-12-06, and the morning pass ran in the slower one.
- **Morning (slow state).** Both games had a 6–7 ms frame once every 16.7 ms (≈60 per second) in every scene, even
  though the display runs at 240 Hz. That was ~40% of wall time, and it held both games' 1% / 0.1% lows at
  ≈145 / ≈134 FPS. The original's title ran at 2013 FPS and used ~100% of a core.
- **Afternoon (fast state).** The stall was gone for both games. The original's title ran at ~3700 FPS on ~170% of
  a core, with no change to either game's settings.
- **Cause:** not found. The same pattern in OpenGL and DX12 points outside both engines, at Windows or the driver.
- **Morning results, for the record** (before the Rusted Mic fixes, frame latency 1): Rusted Mic was +4% to +31% in
  songs, −7% on the title, −19% on the main menu and −65% in freeplay. Its working set was already lower everywhere.
- **Why not to mix passes:** comparisons are only fair within one pass, which is why every table here comes from a
  single afternoon pass of both games. Raw data for both passes is kept with the audit scripts (outside the repo).

### Caveats

- One PC with one GPU, uncapped and windowed, and the PC's state changed during the day (above).
  - With VSync on or a typical 60–240 FPS cap, both games average far above the cap in every scenario here, so these
    differences are headroom.
  - The 0.1% lows show the original's occasional 5 ms frames in the heavy songs, which still fit within a 240 Hz frame.
- Each logger adds a little work per frame. The original runs one interpreted script callback per frame (a few µs), and
  Rusted Mic does one mutex-guarded `Vec` push. At 3000–4000 FPS the callback may cost the original a few percent, so
  the menu gaps could be slightly smaller than shown.
- The original connects to Discord Rich Presence (on by default). Rusted Mic has no Discord app id here, so it doesn't.
- The original's start-up includes its preloader caching assets. Rusted Mic opens `assets.pak` and loads per scene.

## Legal

The code is a derivative of Funkin' source code, used under the Apache License
2.0 (see `LICENSE-APACHE` and `NOTICE`). "Friday Night Funkin'" is a trademark of
The Funkin' Crew Inc. This project is unaffiliated. The game's assets are under a
separate license and are never redistributed by this project.

Video decoding uses [OpenH264](https://github.com/cisco/openh264) (BSD-2-Clause),
compiled from source. Cisco's H.264 patent licence covers only its own prebuilt
binaries, so builds of this project don't carry it.
HEVC cutscenes are decoded by [libde265](https://github.com/strukturag/libde265)
(LGPL-3.0-or-later), whose source is included in `crates/de265-sys/libde265` and
linked statically. Under the LGPL you may rebuild the game against a modified
libde265 from that folder. VP9 cutscenes use [rusty_vp9](https://crates.io/crates/rusty_vp9)
(Apache-2.0). All decoders are built into the game, so no codec downloads are needed.
