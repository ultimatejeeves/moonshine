# Testing the Moonshine beta

Thank you for trying it. So far Moonshine has been run on one PC (Ryzen 7 9800X3D, RTX 5090, Windows 11), so what it does on yours is the interesting part, good or bad.

## Before you start

- Windows 11 and your own copy of the Xbox Series title, build 1.0.2.1. Moonshine contains no game files and cannot help you find them.
- Extract the ZIP to **a new folder of its own**, not over VODKA or an older Moonshine. Settings, saves and caches stay in that folder.
- **If you have saves you care about, copy them somewhere safe first.**
- Check the ZIP against `SHA256SUMS.txt`: run `Get-FileHash -Algorithm SHA256` on it and compare.
- The programs are not signed, so Windows may warn about an unknown publisher.

## What to try

1. Start `vodka-launcher.exe` and follow the setup without help. Note anything that made you stop and think.
2. Did it find the game, and suggest a look that suits your graphics card?
3. Let it download the extras and prepare the shaders. How long did that take?
4. Press Play. With an NVIDIA card Windows may ask for administrator approval once, for a driver setting.
5. Play for twenty minutes or more: drive fast, walk somewhere busy, see a night. Open `F10`, try another preset, press `F1` for the keys.
6. Save, quit, start again and check that the save is there.
7. HDR screens only: turn on HDR10, then try the four HDR sliders on the **Display** tab of `F10`. Do they change the picture straight away, and does it look right with DLSS 5 on and off?
8. Controller: try the stick sensitivity and curve options at the top of the **Controls** tab of `F10`.
9. In the launcher, make a second **Settings profile**, switch between the two and check that each keeps its own settings.
10. Ryzen 9000 only: turn **Zen 5 engine** off and on in the launcher, and play the same place with each.

## What to send back

- Graphics card and its memory, processor, RAM, Windows version and display resolution.
- The preset you used, and roughly what frame rate you saw and where.
- For a crash or a wrong picture: what you were doing, a screenshot if there is one, and the report from **Logs → Copy diagnostics** (look through it before sending). `logs\launcher.log` has the full story.

Send it to the person who gave you the build. Please do not take Moonshine problems to VODKA's community or tracker: they did not make these changes.

## Known limits

- The suggested looks for cards other than the RTX 5090 are estimates. DLSS 5 needs an RTX 50 card.
- Frame generation at 3x and 4x can smear fast ground near the camera and headlight light on the road when the real frame rate is low. Try 2x, or a faster upscaler mode.
- The game itself aims for 60 frames a second at most. Frame generation adds pictures on top of that.
- Coming from an older Moonshine, every shader is translated again once. Let the launcher prepare them before you play.
- The first start after a change of engine or graphics driver is slower while shaders are made again.
- While the **Compiling pipelines** bar is at the top of the screen, things can be missing or black (water, for one). Give it a moment; report what is still wrong once the bar is gone.
- Setting up the Ultimate look downloads more than 1 GB. Keep 20 GB or more free on the drive with the shader cache, and some on C: for the page file Windows grows while the game runs.
- The game pauses its controls and frame generation while another window is in front.
- There is no automatic update. A newer build is a newer ZIP.
- YouTube in the game needs `vodka-tube.exe`, which is not in the ZIP.

## Source

Moonshine is GPL-3.0-or-later. Whoever gives you the build must give you, or offer you, the source it was built from, and you may pass both on under the same terms.
