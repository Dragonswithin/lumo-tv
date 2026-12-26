# Calibrating the screen with a phone

A phone's camera measures what the screen really shows, and Lumo corrects the settings
until it is right. This page keeps the method, the results and the mistakes of the first
tries, as the base for two programs:

- **Lumo TV** gets a calibration app. It shows the test pictures, changes the settings and
  can take everything back.
- **Lumo Remote** gets the other half. It guides the person and measures with the camera.

**Neither is built.** On December 25, 2026, the method worked on one M60-D1 with Lumo's base,
HDMI-5, 1080p at 120 Hz and SDR, and later that day at HDMI-1 with SDR and HDR10 from a
Chromecast. A computer prepared the pictures and ran the calculations, and a small program on
an Android phone took them. It is a part of
[settings that choose themselves](roadmap.md#settings-that-choose-themselves) and the
first step to [help for an older screen](roadmap.md#help-for-an-older-screen).

## What a phone can tell

| Question | Answer |
| --- | --- |
| Do all grays have the same tint as white? | Yes, to about 0.5 percent. This is what it does best. |
| Where does light leak through a black picture? | Yes, as a map of the whole screen. |
| Do the steps from black to white have the right light? | Yes, compared with the screen's own white. |
| Are fine lines blurred or sharpened, and do pixels keep their color? | Yes, from the mean light of fine stripes. The camera need not see single pixels. |
| How far does a bright object glow into black? | Yes. |
| Is white itself right? How many nits? Which colors can the panel show? | **No.** Every camera sees colors in its own way. That needs a color meter. |

So the screen's own white is the reference for everything, and the app never promises
"correct colors". White stays as the person chose it with Color Temperature.

## The camera

- **Raw pictures only.** The usual picture of a phone is sharpened, brightened and
  balanced. The phone has to support `RAW` and `MANUAL_SENSOR` (Camera2). Lumo Remote
  asks for that first and says so if the phone cannot do it.
- **Everything is fixed.** Focus once on a white box, then keep that distance.
  Exposure, sensitivity and focus are set by hand, and the stabilizer is off.
- **Exposure in whole pictures of the TV,** such as 8.33 ms at 120 Hz and its multiples.
  Otherwise the pulses of the backlight show as stripes.
- **The first picture after a change does not count.** Some phones still take it with the
  exposure before.
- **More pictures for dark grays.** 3 or 4 are enough above gray 50. Up to gray 26 it took
  8, and 16 for black. The mean of them counts.
- **Never too bright.** If more than a few cells reach the sensor's limit, take the
  picture again with half the sensitivity.
- **One unit for all.** Divide by exposure and sensitivity. Then pictures with different
  exposures can be compared.
- **Keep the phone awake.** Shortly before its screen turned off, the phone's own face
  detection took the camera away in the middle of a test. The app has to keep the screen on.

## Finding the screen

1. Take a black and a white picture and subtract them. Only the TV changes, so windows,
   lamps and reflections drop out.
2. The outline of the bright shape has four sides. A straight line through each one gives
   the corners more exactly than the corners themselves.
3. Straighten the screen to a fixed grid. 480 by 270 points were enough.
4. Correct the falloff of the lens with the map that the camera gives for each picture.

The phone may stand at an angle. It must not move during a round, so **find the screen
again before every round** and compare the corners at its end. Without that comparison, a black
picture at the same backlight gave seven times the light at the left edge as half a minute
later, while the middle stayed within 2 %. A phone that moves a little is the likely cause: a
narrow strip at the edge then shows the frame of the TV. Large areas in the middle hardly change.

### Following a phone in the hand

Without a stand, the phone moves too much for one position per round. A gray field on black
marks its own place, so look for it **in every picture**:

1. Show a field of about a tenth of the screen on black, and take the area around the screen too.
2. Its middle is the center of the bright area, and the reading comes from there.
3. For a dark gray between two bright areas, take the point halfway between those two.
4. If no field is found, use the last place, and say so. A black picture has none.

It held while the picture moved by 71 of the camera's 4080 columns. With one position for the
whole round, a phone that drifted away gave readings from beside the field.

## The room

A darkened room by day still put as much light on the screen as its own black did. So every
dark gray needs a black picture **with the same exposure right before or after it**, and the
difference counts. For brighter grays, one black picture per round is enough. For the map of
light leaks, subtract the same black picture at backlight 0. Black at three levels of the
backlight also gives the room's own part: the TV's light follows the level, and the room's
does not. With a lamp on beside the TV, it was about 1 % of the black in the middle of the screen.

## The test

| Step | Pictures | Settings meanwhile | What comes out |
| --- | --- | --- | --- |
| 1. Light leaks | Black, white | Backlight 100 and 0, Active LED Zones off | A map, compared with the middle |
| 2. Evenness | Gray 26, 77, 128, white | The person's own | Stains and stripes. Each place is compared with white at the same place, so angle and lens drop out. |
| 3. Steps | 10 grays and white | The person's own | Light and tint of each step |
| 4. Correction | The same again, up to three rounds | Red and blue of the 11-point balance | Even grays |
| 5. Check | 6 grays between those points | The new ones | Whether the curve is right between the points too |
| 6. Fine lines | Stripes one pixel wide in two grays and in two colors, and the plain colors | **Active LED Zones off** | The sharpness that changes nothing, and whether pixels keep their color |
| 7. Glow | A white box on black | Active LED Zones on and off | How much the zones help |
| 8. Colors | Red, green and blue, one by one | The person's own | Whether they add up to white |

A bright picture took about 1.4 seconds and a dark one up to 3: a wait for the TV, then the camera. The TV needs
0.5 seconds for a bright picture, 1 second for a dark one and 2 to 3 seconds after a
change of the backlight or its zones. A round of grays took under a minute,
and steps 3 to 5 about four.

## Correcting the grays

1. For each of the points 5 to 90 percent, take red against green and blue against green,
   and divide both by the same ratio of white. 1 is right.
2. Move only red and blue. Green carries most of the light, so the steps keep their
   brightness. The point at 100 percent stays, and with it white.
3. For the first round, calculate the step. One step of the
   [curve](../base/src/look/tuner.rs) is a thousandth of the whole range. At 5 percent the
   converter takes a quarter of it, and at 10 percent half.
4. Then use the effect that was really measured for each point. The first round usually
   does half of the work.
5. Stop when no point is off by more than about 1 percent, or after three rounds. Keep the
   **best** round, not the last one. The darkest point can overshoot.
6. Each picture mode has its own values. Those of one mode are a good start for the next.

### Shadows

The light of dark grays needs its own round, **after the person has chosen between Active LED
Zones on and off**, because that choice changes it more than anything else.

1. Compare the grays 13, 26 and 51 with gamma 2.2, each above a black picture with the same
   exposure.
2. Move red, green and blue of the points 5, 10 and 20 percent, so that the light changes and
   the tint does not.
3. Measure a dark gray between two bright areas as well. The black picture for it has the same
   bright areas, so that their light in the room and in the lens drops out.

### Colors

A camera does not see colors as an eye does, and its own matrix is only roughly right.
So the reading needs a second leg:

1. Show red, green, blue, their mixes, three pale colors and a skin tone as fields on black, each
   with the same exposure, and white before and after them.
2. Divide by the white of the TV, and turn the result into light, saturation and hue with the
   matrix that Android gives for the camera.
3. Send **the same colors as HDR and as SDR.** What the camera gets wrong is the same in both. If
   only one of them is off, the TV is the cause.
4. If all colors are too pale, use Color, which leaves white alone. For one color that is too dark,
   use its brightness in the color table. Try one step first, and calculate the rest from its effect.
5. Look at the pale color too when correcting a pure one. The same control moves both.
6. Pale colors and skin count more than pure ones, because pictures are made of them. The matrix
   is least reliable for deep blue, so do not correct that by it.

### HDR10

HDR has its own values for each mode, so it needs its own round. The method is the same, with
these differences:

- **Brightness is absolute.** A code stands for a number of nits. This panel is counted as 330
  nits. Up to 100 nits, a field of N nits should have N/330 of that light. Above, the picture
  processor bends the curve to fit the panel, and those fields only show whether it does.
- **The middle grays set the scale,** not the brightest field. That one had 36 % more light than
  the field of 400 nits in one round, and 17 % in another. The cause is open.
- **The pictures have to be HDR.** Here a video with 3840 by 2160 pixels, 10 bits and PQ ran on a
  Chromecast, with the fields 0, 1, 2, 5, 10, 20, 50, 100, 203, 400 and 1000 nits for 3 seconds
  each. The state of Lumo says whether the input really gets HDR10.
- **The zones stay on.** All lamps are at full light, and without the zones black would be gray.

A video cannot wait for the phone. Ask the player for its position, and take each picture at
least a second after its part has begun.

## Results on one TV

These are camera readings of one panel, not values for others.

| Reading | Before | After |
| --- | --- | --- |
| Mean tint of the grays against white, Computer | 3.0 % | 0.2 % |
| The same in Calibrated Dark | 3.0 % | 0.4 % |
| Largest tint | 5 to 7 % too red, 9 % too little blue in dark grays | about 1 %, and 3 % below gray 13 |
| Grays between the points | up to 5 % | under 1 % |

- **Light leaks.** The brightest place at the edge of a black picture had 3.2 times the light
  of the middle. No setting removes that. Less backlight and Active LED Zones hide it.
- **Active LED Zones.** Close to a white box they cut the glow to a quarter, and far from it to
  a sixth. They also change the steps: middle grays had up to 13 % more light, and dark ones
  about 23 % less. Without them, the steps from gray 77 up were within 4 % of gamma 2.2.
- **Shadows with Active LED Zones.** Beside bright areas they were too dark, and how much
  depended on the scene. Raising the dark points helped only in part: what is right for a dark
  scene is still too dark beside a window, and more would wash out the dark scene.
- **Black Detail** did not help. Low changed nothing that could be measured with plain grays,
  and Medium made them 3 to 7 points darker.
- **Pure colors.** Red, green and blue one by one gave only 70 to 82 % of what they give
  inside white. It was the same in both modes, with and without the zones. The
  cause is open.

### Shadows and the zones

Light of a dark gray, where 100 % is gamma 2.2:

| Setting | Scene | Gray 13 | Gray 26 | Gray 51 |
| --- | --- | ---: | ---: | ---: |
| Zones on | The gray alone | 61 % | 73 % | 96 % |
| Zones on, dark points raised | The gray alone | 99 % | 108 % | 106 % |
| The same | Beside large bright areas | 67 % | 75 % | 85 % |
| Zones off, the same points | Beside large bright areas | 157 % | 118 % | 104 % |
| Zones off, corrected | The gray alone | 99 % | 100 % | 99 % |

With the zones on, gray 26 had 74 % beside large bright areas, 82 % beside a small one and
96 % beside large weak ones. Without them it had the same light beside bright areas as alone, so one
correction fits every scene. Between the points, gray 38 was 7 % too dark after the last round.

The price is black: without the zones, a black screen had about 20 times the light, 0.08 % of
white, and the light leaks show. In a comparison without names, the owner of the TV chose the zones off,
because the deeper black cost too much detail in dark scenes.

### Colors in Computer

At HDMI-5 the mixed colors were too pale and the pure ones too dark. Color alone corrected most of
both. It went from 50 to 62, and the grays do not depend on it:

| Color | Saturation before | after | Light before | after |
| --- | ---: | ---: | ---: | ---: |
| Skin | 84 % | 105 % | 98 % | 98 % |
| Pale red | 83 % | 103 % | 103 % | 103 % |
| Pale green | 81 % | 99 % | 93 % | 94 % |
| Pale blue | 72 % | 88 % | 107 % | 108 % |
| Pure red | 104 % | 101 % | 69 % | 98 % |
| Pure green | 99 % | 98 % | 66 % | 80 % |

The mean error of these six went from 11.9 to 4.8. Calibrated Dark at HDMI-1 with SDR did not need this.
So Color is one more value that belongs to the mode and the input.

### HDMI-1 with a Chromecast

Mode Calibrated Dark, with its usual backlight: 30 for SDR and 50 for HDR10. Light of dark grays, where 100 % is right:

| Picture | Before | After |
| --- | --- | --- |
| HDR10, fields of 1, 2, 5 and 10 nits, zones on | 74, 65, 63 and 84 % | 95, 90, 79 and 90 % |
| HDR10, 5 and 20 nits beside bright areas | 73 and 89 % | 91 and 101 % |
| SDR, grays 26, 38, 51 and 77, zones off | 55, 54, 67 and 80 % | 89, 106, 102 and 99 % |
| SDR, grays 26 and 51 beside bright areas | 53 and 64 % | 87 and 98 % |
| Mean tint, HDR10 | 3.5 % | 0.8 % |
| Mean tint, SDR | 2.6 % with the values of HDMI-5 | 2.2 % |

- **Every input needs its own dark points.** HDMI-1 goes through the picture processor and
  HDMI-5 does not. With the zones off, HDMI-1 was still much too dark in the shadows.
- **HDR10 colors were too pale,** those of SDR were not. Color and the brightness of green
  corrected that in three rounds:

  | Color | SDR | HDR10 before | HDR10 after |
  | --- | --- | --- | --- |
  | Saturation of skin | 102 % | 84 % | 104 % |
  | Saturation of pale red, green and blue | 105, 96 and 85 % | 86, 81 and 72 % | 107, 94 and 89 % |
  | Light of pure green | 72 % | 65 % | 92 % |
  | Mean error of six colors, in the units of CIELAB | 7.7 | 13.2 | 4.3 |

  The price was deep blue: its light rose from 121 to 169 %. The brightness of blue takes that
  back, but pale blue loses as much or more. At -20, deep blue had 144 % and pale blue 88 %, and at
  -29 it was 129 and 82 %. The sky counts more, so it stays at -10, which by calculation
  leaves pale blue at about 98 % and deep blue at about 156 %. That value was not measured.
- **What is left.** In SDR, red is 9 % too weak at gray 26 and 7 % at gray 38. Gray 13 read
  157 %, but that picture ended after its part of the video, so the number is not reliable.
- **4K HDR arrives.** Lumo got 3840 by 2160 at 60 Hz as HDR10. The Chromecast also sent a video
  with 24 pictures a second like that.

### Sharpness

The number that changes nothing depends on the mode. Upright stripes one pixel wide,
against the mean of their two grays:

| Sharpness | Calibrated Dark, two neighbors share a color | Computer, every pixel keeps its color |
| ---: | ---: | ---: |
| 0 | 0.90 | 0.89 |
| 4 | 0.93 | |
| 5 | **1.03** | 0.92 |
| 7 | 1.08 | 0.94 |
| 10 | 1.25 | 0.97 |
| 14 | | **1.00** |
| 20 | | 1.08 |

Stripes that lie flat stayed between 0.96 and 0.99 with every value. With stripes in two colors,
Calibrated Dark kept 0.86 of the green light and Computer 0.96. If two neighbors had
exactly one color, it would be 0.82. That is why text belongs in Computer.

## Mistakes to avoid

- **Fine lines with the zones on.** The first try gave 7 as the neutral sharpness of
  Calibrated Dark: 0.99, but 1.08 in the next round. The zones change the light of middle
  grays and need time to settle, which is the likely cause. Without them, readings came
  back within 1 %.
- **Only plain grays.** A gray that fills the screen says little about a real scene as long as
  the zones are on. Always measure one beside bright areas too.
- **One mode for all.** That 7 was also taken for the other modes, where it is wrong.
- **One reading.** The error only showed because the same picture came again in another round.
  The app should repeat one picture at the start and the end, and start over if they differ.
- **Colors changed on the way.** A tool that makes the video may convert raw pictures by itself.
  Decode the finished video and compare its numbers with the intended ones.
- **A test that needs a still hand.** See [the way to follow it](#following-a-phone-in-the-hand).
- **Throwing away a good half.** If the second round fails, keep what the first one has proved.
- **A phone that moves out of sight,** or another app that takes the camera. Stop, say so, and put the
  settings back.
- **White pictures without a warning.** They hide everything else on the screen. Say before
  how long it takes, and show the progress in the picture.
- **Starting again by itself.** After a failure, the person may have put the phone down. Every
  try needs a new yes, a countdown, and a look at whether the phone is unlocked.

## Rules for both apps

- **Ask first, and take everything back.** Read all picture settings before the first change.
  Put them back after an error, a lost connection or a cancel. At the end, the person
  chooses between before and after.
- **Let the eyes decide.** Show the same picture in turns with the old and the new values.
- **Give the result a name.** Without one, the person found nothing new in the list of picture modes
  and did not know how to use it. A saved mode shows it, and holds SDR and HDR together. Say too that
  each input chooses its mode by itself.
- **The values stay on their TV.** They are saved like any other setting there. They never go
  into the source, a download or another TV.
- **No photos of the room.** The phone keeps only the numbers of the screen's grid, in memory,
  and sends nothing to anyone but the TV.
- **Nothing outside the usual settings.** The app uses the 11-point balance, Sharpness, the
  backlight and its zones. It never writes to the memory of the chips or the factory values.

## What each app needs

| Lumo TV | Lumo Remote |
| --- | --- |
| Draws the test pictures exact to the pixel, in the size and rate of the input | Explains where to put the phone, and checks distance, angle and room light |
| Takes "show picture N" and "read and change settings" from the paired phone | Asks for the camera, takes raw pictures and works out the grid |
| Keeps the settings from before and restores them by itself if the phone goes away | Works out the correction and shows the map, the steps and the progress |
| Offers the comparison and the reset | Works without the camera too: the person compares by eye |

The settings themselves already work over the [phone interface](phone-api.md), so an
older TV app would not break. Showing a picture is new. Each step should also be a named
command for [AI assistants](roadmap.md#ai-control-for-every-lumo-app).

## Still open

- **The TV's own pictures.** Every picture came through HDMI-5. Whether one that Lumo draws
  itself goes through the same curve and sharpness is not known. If not, it cannot replace a
  picture from the input.
- Game, HDMI-2 to 4, HLG, and SDR in UHD.
- Deep blue in HDR10, and colors deeper than BT.709. Pure P3 red and green looked hardly deeper
  than those of BT.709. The brightest gray field also needs another look.
- Why pure colors have less light than inside white. More Color makes up for most of it in Computer.
- Other phones. One had a raw picture of 4080 by 3060 cells, with the screen across a third of it.
- A comparison with a color meter.
