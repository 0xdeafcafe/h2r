# The game in a headset

<!-- Written by `cargo xtask studio-docs` from `crates/apps/studio/assets/guide/headset.md`. Do not edit it here. -->

[ick](../README.md) · [Every feature](../README.md#every-feature)

Look at a level as a headset would, hold each weapon the way it should be held, and set comfort and the buttons. None of it needs a headset or a running game until you want to try it. Your disc is never written to.

**To open it:** **Game > Inspect > VR**.

## What is where

- **Look**: The open level through two eyes, with your hands in it (`1`)
- **Weapons**: The gun in the hands, with a handle for each place it is held by (`2`)
- **Controls**: Both controllers and what each button does (`3`)
- **Speed**: Whether it is smooth in the headset, and whose fault it is when it is not (`4`)
- **Comfort**: How turning, walking and height feel
- **Menu and HUD**: Where the menu's panel and the HUD hang

## Things people do first

1. **Look round**: Open a level, drag to look and walk with the arrows.
2. **Pick how it feels**: Under **Start from**, take **Gentle**, **Seated** or **Quick**. The picture shows it at once.
3. **Move the menu**: Press **Menu**, then drag the panel. Drag its corner to make it wider.
4. **Hold a gun better**: In **Weapons**, drag the dots for the right hand, the left hand and the stock. **Original** has the game's own view beside it.
5. **See it move**: Press **Reload**, **Melee** or **Throw**.
6. **Change a button**: In **Controls**, drag an action onto a button. A button with two actions is marked.
7. **Try it in a headset**: Press **Start VR test**, then **Stream to the headset**.
8. **Fix a hold while you wear it**: Turn on **Fit in the headset**. The left trigger moves the gun, `X` puts the left hand where it is, `Y` takes a step back.

## What Cmd+S keeps

How each weapon is held, comfort, the menu, the HUD, the buttons and the stream, in the VR files that come with the game. The rows under the running game's own settings are kept by the game.

## What the game can't do

- Darken the edges of the view while you move.
- Hold the gun in the left hand.
- Have other buttons for one vehicle or one weapon. It knows on foot, in a vehicle and two weapons.
- Leave parts of the HUD behind when you turn your head.

## What ick can't do yet

- Show a moved left hand, stock or muzzle before a level is loaded again.
- Show a changed scope before the game is built again.
- Say what a real headset sees across. The picture's width is a guess until you wear one.

## Read next

- [Consoles, phones and headsets](devices.md): put the game on a headset
- [Playing and trying](playing.md): try it on this Mac first
- [When something is wrong](wrong.md): when something fails
