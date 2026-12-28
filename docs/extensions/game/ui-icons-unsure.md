# Icons whose meaning is a guess

Status: Open. 29 of the catalogue's icons wait for the owner's word.
Code: `content/ui/icons.yaml` (each has `unsure: true`).

An answer is a number and a word: "7 yes", "12 is a turret", "15 leave out".
A yes takes `unsure` off the entry; a no changes its name and words. The
pictures are the disc's and are not in the repository. To see one, open the
icon picker in Studio and search its name, or decode the bitmap:

```
h2 bitmap mainmenu 'ui\global_bitmaps\live_icons' --out /tmp/icons
```

Images count from 0. A character of the game's fonts is given by its code.

## People and Xbox Live

Bitmap `ui\global_bitmaps\live_icons`, unless it says another.

| No. | Name | What it looks like | The guess | Where | The question |
|---:|---|---|---|---|---|
| 1 | `person-invite` | a person in a ring, held out | a friend request | image 2 | a request received, or one sent? |
| 2 | `invite-sent` | a controller held out | a game invitation sent | image 7 | sent, or received? |
| 3 | `invite-sent-2` | the same again | as 2 | image 31 | what sets it apart from 2? |
| 4 | `received` | an arrow curling down in a ring | something came in | image 8 | a message, a download, or a reply? |
| 5 | `profile-network` | a person in a ring, large | online | `ui\screens\game_shell\settings_screen\player_profile\edit_profile`, image 4 | which row of the player profile is it for? |

## Marks

Characters of the game's fonts.

| No. | Name | What it looks like | The guess | Where | The question |
|---:|---|---|---|---|---|
| 6 | `saved` | a down arrow in a blue circle | saved here | `E007` | saved, or downloaded? |
| 7 | `smile-wink` | a smile with a wink | liked it, as a joke | `E000` | is it one of the feedback faces? |
| 8 | `smile` | a smile | liked it | `E001` | the best mark of the feedback faces? |
| 9 | `face-neutral` | a straight face | neither way | `E002` | the middle one? |
| 10 | `face-angry` | an angry face | did not like it | `E004` | the worst one? |

## The HUD's markers

Bitmap `ui\hud\bitmaps\new_hud\hud_waypoints`.

| No. | Name | What it looks like | The guess | Where | The question |
|---:|---|---|---|---|---|
| 11 | `waypoint-double` | two pointers | here, and it matters more | image 1 | what does the game mark with it? |
| 12 | `waypoint-diamond` | a diamond | a place, plain | image 6 | what does the game mark with it? |

## Weapons

Numbers 13 to 16 are characters. Numbers 17 to 19 are in
`ui\hud\bitmaps\new_hud\backpack_weapons`, the weapon on the player's back.

| No. | Name | What it looks like | The guess | Where | The question |
|---:|---|---|---|---|---|
| 13 | `sentinel-arm` | an arm with lines | the sentinel's beam | `E127` | the beam, or the Enforcer's needles? |
| 14 | `sentinel-arm-2` | an arm with sparks | the same weapon | `E129` | how does it differ from 13? |
| 15 | `turret` | a heavy gun | a gun on a stand | `E118` | the human one, or the Covenant one? |
| 16 | `turret-2` | the same, shorter | a gun on a stand | `E119` | the other of the two? |
| 17 | `held-sentinel` | a small sentinel weapon | the sentinel beam | image 13 | right weapon? |
| 18 | `held-fuel-rod` | a small fuel rod cannon | the fuel rod cannon | image 14 | right weapon? |
| 19 | `held-sentinel-arm` | a small sentinel arm | the arm of 13 | image 15 | right weapon? |

## Medals

Characters of the game's fonts.

| No. | Name | What it looks like | The guess | Where | The question |
|---:|---|---|---|---|---|
| 20 | `bomb-taken` | a medal's outline | took the bomb | `E087` | taken, or planted? |
| 21 | `bomb-taken-colour` | the medal in colour | took the bomb | `E055` | the same medal as 20? |

## Emblem shapes

Bitmap `ui\global_bitmaps\emblems\foreground`. These are names for a shape and
nothing more: the question for each is whether it has a better name.

| No. | Name | Where |
|---:|---|---|
| 22 | `emblem-heart-chevron` | image 20 |
| 23 | `emblem-rays` | image 28 |
| 24 | `emblem-eye` | image 29 |
| 25 | `emblem-web` | image 37 |
| 26 | `emblem-lobes` | image 46 |
| 27 | `emblem-spike` | image 48 |
| 28 | `emblem-blade-beast` | image 51 |
| 29 | `emblem-thorn` | image 52 |
