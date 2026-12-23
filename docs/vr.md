# VR

vana-client can show the game in a VR headset through [OpenXR](https://www.khronos.org/openxr/). It is not retail
(FFXI never had VR) and it is off unless asked for. The code is in `crates/vana-client/src/xr/`.

What works now (phase 1): in the world, each eye sees the 3D world from its own position, so it has depth, and
turning or moving your head looks around it. The UI (menus, chat, the map) floats on a see-through layer 2 m in
front of you. The title screen and the lobby are shown on a large flat screen floating there instead.

## Trying it

- Turn on Settings' **VR** (the VR page in the classic UI, VR > Headset in the modern one; config `vr`), or run with
  `FFXI_VR=1` for one run. Either one is read at start-up.
- Start your VR runtime's service first if it needs starting by hand (Monado's `monado-service`); SteamVR starts on
  its own when the client asks for it.
- The game window stays on the desktop as usual and takes the keyboard, mouse and gamepad. In the world it shows the
  left eye's view with the UI over it; elsewhere the same picture as the headset.
- No runtime, no headset, or any failure: the log says `VR unavailable: ...` and the game runs on the desktop only.
- `vana-client vr-check [--seconds N]` checks VR without the game: it opens a session and shows a test pattern
  (red, green, blue and white checkered corners) for 20 s.

## The pieces

- **The headset** (here a PS VR2) is driven by a **runtime**: the program that tracks the headset, and composites
  and distorts what apps hand it for the lenses. SteamVR and Monado are runtimes; so are WiVRn and Meta's.
- **OpenXR** is the standard API between apps and runtimes. The client speaks only OpenXR, so it never knows or
  cares which runtime is running: the same build works on SteamVR and on Monado.
- **The OpenXR loader** (`libopenxr_loader.so.1`, the distribution's `openxr` package) is what the client loads. It
  finds the system's active runtime from `~/.config/openxr/1/active_runtime.json` (a link to a runtime's manifest)
  and forwards every call to it. `XR_RUNTIME_JSON=/path/to/manifest.json` overrides that for one process: that is
  how a test run uses Monado while SteamVR stays the system's runtime. The client opens the loader at run time, so
  a machine without it runs the game as before.

## How the client starts VR

The runtime has to share the GPU with us: it reads the images we draw straight out of our GPU memory. So it decides
some things about our Vulkan setup, and the start-up order follows from that (`XR_KHR_vulkan_enable`):

1. **OpenXR instance and system** (`Start::new`). The instance is our connection to the runtime; the "system" is the
   headset. Here we also ask the runtime for the Vulkan **instance extensions** and **device extensions** it needs
   (for example `VK_KHR_external_memory_fd`, which lets two processes share GPU memory).
2. **Our Vulkan instance** (`Start::wgpu_instance`). Normally wgpu creates it on its own; for VR we have wgpu-hal
   create it with the runtime's instance extensions added, then hand it to wgpu (`Instance::from_hal`).
3. **The GPU** (`Start::device`, then `Gpu::for_xr` in render/mod.rs). The runtime says which physical GPU drives
   the headset; we must use that one, so the adapter is picked by its `VkPhysicalDevice` rather than by name. The
   device is opened with the runtime's device extensions added.
4. **The session** (`Start::session`): our Vulkan instance, GPU, device and queue are handed to the runtime. From
   then on the runtime moves the session through states, which it reports as events (`Xr::poll`):
   - `IDLE` -> `READY`: we call `xrBeginSession` and start submitting frames.
   - `SYNCHRONIZED` -> `VISIBLE` -> `FOCUSED`: our frames are being shown (`FOCUSED` also means we get input).
   - `STOPPING`: we call `xrEndSession` and stop submitting (the headset went to sleep, for example).
   - `EXITING` / `LOSS_PENDING`: the runtime is going away; the client drops VR and goes on on the desktop.

## Each frame

`App::redraw` (client/mod.rs) calls `Xr::begin_frame` before anything is drawn, then `draw_eyes` (the world) or
`draw_screen` (anywhere else) before the frame's last GPU submit, and `end_frame` after it:

1. `xrWaitFrame` blocks until the runtime wants the next frame, and says when it will be on the lenses (the
   predicted display time). This paces the loop to the headset's refresh rate (90 or 120 Hz). It must be the only
   clock: while it runs, the frame limit stands aside and the desktop window presents without waiting for the
   monitor's vsync (`set_vr_paced`). A second clock at another rate (a 144 Hz monitor beside a 120 Hz headset) makes
   the loop miss some of the headset's displays, which shows as judder. Every 5 s the log has a line with the frames
   per second, the headset's rate, the displays missed, and the CPU and GPU time a frame.
2. `xrBeginFrame`, then `xrLocateViews`: where each eye will be at that display time, and its field of view. This
   has to come first: the world is drawn from those eye positions.
3. A **swapchain** image is acquired per layer. A swapchain is a small ring of images (three here) owned by the
   runtime: we draw into one while it shows another. The images are the runtime's; we wrap each one as a wgpu
   texture (`texture_from_raw`, `create_texture_from_hal`) without taking ownership.
4. What is to be shown is drawn into the images by a small render pass (`render/vrblit.wgsl`). A render pass, not a
   plain copy, because OpenXR wants the image back in the "colour attachment" layout, which is how a render pass
   leaves it.
5. The frame is submitted to the GPU, the images are released back to the runtime, and `xrEndFrame` hands the
   runtime a list of **composition layers** to show.

### Layers

A layer is something the runtime composites for the lenses. Three kinds are used:

- A **projection layer**: one image per eye, each drawn from that eye's pose with that eye's field of view. The
  runtime knows the pose each image was drawn for, so if your head moved a little since (the frame took time), it
  shifts the images to match where your head is now ("reprojection"). This is the world.
- A **quad layer**: a flat rectangle placed in space, drawn for both eyes. The flat screen is one.
- A **cylinder layer**: a section of an upright cylinder, drawn for both eyes. The UI's parts are these (quads where
  the runtime has none). They have see-through parts (their alpha), which the runtime blends over the world.

The quads sit in the **LOCAL reference space**, a space fixed to the room, so they stay put when you move your
head. Where LOCAL's origin is depends on the runtime (SteamVR puts it at its saved seated position, which can be far
from your head), so the screen is placed from the head itself: on the first frame the head is tracked, the **VIEW
space** (the head) is located in LOCAL, and the screen goes 2 m ahead of it at eye height, turned to face you. It is
placed again when the runtime re-centres (SteamVR's Reset View sends `ReferenceSpaceChangePending`).

### The UI in the world

A flat game's UI is laid out for a monitor. Moved into a headset as one flat panel it either covers the world or sits
where the eyes can't read it. Sorting windows into groups by name and placing the groups (the first try) put
whatever the list didn't know, such as a mod's hotbar, in front of the eyes. So the UI keeps your layout
(`xr/panel.rs`): the window is wrapped round your head on one upright cylinder, 1.4 m away by default.

- Across, the window's whole width spans 90 degrees by default: a window at the left edge is 45 degrees to your left.
- Down, the same length per pixel: the screen's middle is at eye level, its bottom about 25 degrees below.
- So what you put at the bottom of the screen (hotbars, gauges, the chat) is a glance down, what you put at its
  edges is to the side, and the middle stays clear for the world, as on the monitor.
- Every window is a section of the same cylinder, so all bend alike, the wide ones too. That is OpenXR's **cylinder
  layer** (`XR_KHR_composition_layer_cylinder`, which Monado and SteamVR offer): a layer the runtime draws on the
  inside of a cylinder round a point, given its radius, the angle it spans and its aspect. A runtime without it
  gets flat quads standing upright round the same circle.
- Windows that would overlap (they may touch on the monitor) are pushed apart, 8 pixels between them.
- The windows that take the keys come to the middle, a little below eye level and nearer (6 / 7 of the distance: 1.2 m
  by default), drawn over the rest: the chat while you type in it, the focused window with its menus (the modern main
  menu's column, the classic menu windows, which stay there while a window without a cursor opened from them, such as
  Status, is up).
- Settings' VR page (VR > Menus in the modern UI) sets the cylinder's shape (`panel::Shape`): **VR Menu Distance**
  (its radius) and **VR Menu Size** (100 % is 90 degrees at the default 1.4 m) work as a real screen would: twice as
  far looks half as big, so distance alone is seen as the UI moving away, not only felt as where the eyes focus. The
  UI's image is drawn at the pixels its angle takes in the headset. **VR Lower Spread** is how much further down the
  lower half goes (120 % by default).
- The top bar, and what is drawn over the world rather than in a window (damage numbers, a Lua mod's HUD drawing),
  are not shown in VR.

The whole hangs on a frame that follows the body lazily: it holds still while the head looks round it and swings back
in front once the head has turned more than 70 degrees away (past the layout's edges, so a look at a window there
does not move it). Pinning a HUD to the face moves it with every small head motion, which makes people ill.

How it is drawn, without touching the window or the saved layout:

- The UI is drawn for the window as always. Then it is drawn a second time into the **atlas**, a texture two windows
  wide and two high, one cell per group of windows (`render/vrui.rs`: menus, the HUD, the party, the chat), each at
  its place on the screen. The retail windows' draws carry their group (set as each window draws); the modern UI's
  shapes are copied by egui layer before egui flattens them and drawn by a second egui renderer. So a menu open over
  the chat log is in the menu's cell only, not on the chat's panel too.
- Each window drawn also leaves its **box** (the rect it covered). Boxes of one group that touch are joined into
  **parts** (those with the keys only with each other, so they leave the rest behind). Every part is its own layer,
  cut from the atlas by OpenXR's sub-image rect.

The mouse still moves over the window's layout: its pointer is drawn on whichever part it is over.

### The world in stereo

Each eye draws the world at the size the headset asks for, or smaller by Settings' **VR Resolution** (VR
page): Native, or FSR's modes Ultra Quality 77 %, Quality 67 %, Balanced 59 %, Performance 50 %. Drawn smaller, the
eye's finished world goes up to the headset's size through AMD FidelityFX Super Resolution 1 (`render/upscale/fsr1.rs`):
EASU, an edge-aware upscale that keeps edges sharp where a plain stretch would blur them, then RCAS sharpening
(Upscaling Sharpness; off skips it). FSR 1 looks at one frame only, so it never ghosts, which matters more in a
headset than on a screen. The name plates and marks are drawn after it, at full size. The UI is not part of those
images (it goes to its own layers, below), so text stays as sharp at 50 % as at Native; only the world gets softer.
A runtime that needs a big recommended size for its own layers to look sharp (Monado's scale percentage) can keep it,
with the world drawn smaller.

`render/stereo.rs` makes each eye's camera from two things: the game's camera (where it is, and which way it faces
on the level) and the head (how it moved and turned since VR began). The game camera's pitch is left out: in a
headset the horizon must stay level with the room, or the world seems to tilt under you, which makes people ill.
So the mouse or stick still turns the camera around your character, and your head looks around from there.

The game's camera already stops short of walls (it is pulled in toward the character when a wall is between them),
but a head that leans or steps from there could still put an eye inside a wall or under the floor. So the head's
place is tested too, with the same collision the game's camera uses (`Ground::cam_ray`, which lets the camera
through the faces retail marks as see-through for it): a line from the game's camera to the head, then one from the
head to each eye. Where one meets a wall, that point stops 0.3 m in front of it (`stereo::WALL_GAP`: the near plane
is 0.1 ahead, and a headset's wide view puts its corners about 0.2 out), so the near plane never cuts into the
surface. Turning the camera with the mouse or stick moves the game's camera, which is already held off walls, and
the head is tested from there, so both ways are covered. Leaning into a wall feels like the head stopping at it,
not like a jump.

The headset also fixes the field of view, so retail's zoom (the zoom keys and wheel change the focal length) would
only change the name plates' size. In VR they move the camera in and out instead (`camera::vr_zoom`, the same scale
a Lua mod's distance sets, half to three times retail's distance), locked on too; both keys together go back to
retail's distance.

An eye's field of view is not symmetric: each eye sees further outward than inward, and further down than up.
OpenXR gives it as four angles. The usual projection matrix only takes one angle and an aspect ratio, so an eye's
frustum is made from the symmetric one plus an offset (the same slot the upscaler's sub-pixel jitter uses, which
the upscaler is off for in VR).

Drawing the world twice has a catch. Each pass uploads its settings (the camera among them) with
`queue.write_buffer`, and those uploads only land when the next batch of GPU work is submitted. Two eyes recorded
into one submit would both see the second eye's camera. So the right eye is drawn and submitted on its own, then
the left (`world_eyes` in client/mod.rs). What happens once a frame stays once a frame: animation, the effects'
simulation, which actors are culled (from the "head" camera, whose view holds both eyes'). The effects are placed
in the first eye's view space by their GPU update; the second eye draws them through one more step from the first
eye's view to its own.

Some screen effects keep a picture between frames: a zone change holds the last frame while it fades to black, a
cutscene's crossfade (op 0x10) fades out a snapshot of the shot before the cut, and the feedback blur draws over
the frame before. Each eye keeps its own copies (`screen_fx_right`, swapped in while the right eye draws), or the
right eye would show the left eye's picture, which reads as one eye not fading.

### Comfort

A view that moves without your head moving is what makes people sick in VR: the eyes say you move, the inner ear
says you don't. Settings' **VR Comfort** page (VR > Comfort in the modern UI; `client/comfort.rs`) tones down what
the game does to the view on its own, in the headset only (the defaults are retail's):

- **VR Screen Shake** scales effect op 0x5f's view shake (`camera::Shake`).
- **VR Flashes** scales the full-screen flashes (event op 0x72 and the effects' flash).
- **VR Trails** drops op 0x0e's feedback blur, the zooming trail over the whole view.
- **VR Cutscene Camera**: Blink holds a cutscene's (or a camera rig's) view still until the camera has moved 1.5 m
  or turned 25 degrees from it, then jumps there behind a 0.12 s fade to black and back, at most every 0.5 s. The
  view never slides or turns on its own; the darkness goes over the scene as the fades' multiply does.

### Marks over actors

The name plates, the target cursors and layout mode's cursor are 2D pictures placed where a world point lands on
the screen. On a flat screen that is one projection; in a headset each eye needs its own, or the mark floats at
the depth of the UI panel instead of the actor's. So while the world draws in stereo the HUD only records them
(`EyeMarks` in client/mod.rs: plates on or off, each cursor's world point), and after the eyes are drawn each eye
gets a small UI batch of its own, projected through its camera and drawn over its finished frame, tested against
its depth (so a wall in front still hides a plate). The batch is built once the frame's head pose is known: built
earlier, with the last frame's pose, the marks would swim against the world as the head turns.

An eye's batch uses a canvas of UI pixels sized so a mark covers the same share of the view as on the screen, made
`MARK_SCALE` (1.5) times larger, since a headset has fewer pixels to a degree (`stereo::mark_canvas`). Damage
numbers need none of this: they are effects, drawn in the world already.

The mouse pointer is the game's sprite, drawn on the UI part it is over in VR even when the hardware mouse is on (the
headset cannot show the system's arrow). Clicks still land where the flat camera would put them, not where the eye
sees the world; pointing into the world in VR is for the controllers.

Not yet in VR: the modern UI's own target arrows (both UIs show the retail arrow), what the Lua mods draw at world
points, the upscaler, 3D LCD Mode, and the occlusion test that hides actors behind walls (its test boxes are made
from one camera).

### The screen's sharpness

A 2560x1440 frame on a 2.4 m screen 2 m away covers about 62 degrees, but a PS VR2 shows only about 19 pixels per
degree there: several game pixels fall on each headset pixel. The runtime has to shrink the image as it draws the
quad, and how well it does that decides whether thin lines stay lines. SteamVR filters properly. Monado reads one
point of the image per headset pixel, so lines between those points vanish, others survive, and text turns jagged
and shimmers as the head moves.

So the client shrinks the frame itself, to about the size the runtime will draw it:

- **Size.** OpenXR reports each eye's recommended resolution (`xrEnumerateViewConfigurationViews`) and field of view
  (`xrLocateViews`, four angles per eye). Width over the tangents of the angles gives pixels per unit of tangent;
  the screen is SCREEN_WIDTH / SCREEN_DISTANCE = 1.2 units wide, so that many times 1.2 is the headset's pixels
  across it (`Xr::density`, `screen_size`). The swapchain is made that size, never larger than the game's frame.
- **Filter.** Each output pixel covers a patch of the game's frame (its footprint, from the shader's `dpdx` /
  `dpdy`). The blit takes up to 6 x 6 bilinear taps spread over it and averages them: every game pixel counts,
  so a 1-pixel line becomes a fainter line, not a gap.

The runtime then draws the screen near 1:1, where even a one-point read is fine.

### Colour

The game's pixels are gamma-encoded (as a monitor wants them), and light only adds up correctly in linear values:
averaging a white and a black pixel's bytes gives 128, which shows at about 21% brightness, not 50%, and thin bright
lines would come out too dark. So the blit reads the frame through an **sRGB view** of the copy: the GPU decodes
each texel to linear before it filters and the shader averages linear light. The swapchain is an sRGB format too, so
the GPU encodes the result back on store (a plain one gets it encoded in the shader), and a flat area's bytes come
out exactly as the game drew them.

The UI layer has transparency, which takes one more idea: **premultiplied alpha**. The UI is drawn into a cleared,
fully transparent image instead of over the world; where a window is half see-through, its pixel ends up holding
its colour already multiplied by its coverage (alpha), and the alpha itself. "Over" is then simply `ui + world x (1 -
alpha)`. The window gets the layer composited exactly that way (`Mode::Over`), so it looks as it did. For the
headset the atlas is copied into its image (`Mode::Layer`): the colour is divided by alpha, decoded to linear, and
multiplied back, because the runtime
composites in linear light. Text the UI adds on top (colour with no coverage) stays added light.

## Controllers

OpenXR reads controllers through **actions** (`xr/input.rs`): the game declares what it wants (a stick, a trigger, a
face button, where the controller points) and suggests, per controller type (an **interaction profile**), which
inputs those are. The runtime binds them to the controllers in use, translating between types it knows, and can let
the player rebind them (SteamVR's controller binding screen). Suggested: the PS VR2 Sense controllers
(`/interaction_profiles/mndx/pssense_controller_mndx`, Monado's, with `XR_MNDX_psvr2_interaction`), Meta Touch,
Valve Index and the simple controller every runtime has. The log names the profile each hand is bound to.

The controllers play as a gamepad (`gamepad::vr_pad`), through the same path and button layout as a real pad, so
every pad function works and the Controller settings apply. On the Sense controllers: cross confirms and circle
cancels (A / B), square and triangle are X / Y (the main menu, the active window), the grips the bumpers, the
triggers the triggers (macros), the sticks move and turn the camera and press as L3 / R3, Options is Start and
Create is Back. They have no d-pad, so in a menu the left stick stands in for it. They play whether or not the
desktop window has the focus, and with the Gamepad setting off.

The **laser** (`xr/laser.rs`) points at the UI: a beam from the controller (its aim pose, which the runtime puts at
the controller's front), and the pointer goes to the window pixel it meets (`panel::Layout::hit`, the same mapping
the drawn pointer uses), on the lobby's floating screen too. The beam always shows, in the theme's accent colour: off
the windows it runs on to the surface they are on (the cylinder, or the lobby screen's plane), so its end shows where
it is about to land, with a dot at its end (the dot keeps its apparent size at any distance). The trigger clicks;
pulling the other hand's trigger hands the laser over, wherever it points (on the UI the pull clicks too; off it the
pull is kept from the pad). A trigger pointing at the UI is the laser's, not the pad's; pointing anywhere else it is
the pad's trigger as before. A held click keeps the pointer still until the aim
turns a degree (a pull jerks the hand), and never turns the camera. A drag stays on the part it pressed on: the
pointer follows the ray on that part's surface, past its edges, so a dragged window follows the beam however the
layout moves round it.

The rays are steadied. Runtimes lose a controller's position now and then (the PS VR2 driver often, for moments):
the location then says valid but not tracked, and the runtime's guess at the position drifts, up to a metre away.
While lost, the beam starts where the controller was last tracked; when it is found again the beam glides there
(and to any turn the runtime corrects) over about a tenth of a second instead of jumping. Before a controller is ever
tracked, its beam starts at an arm's reach below the head. Jitter is filtered with the one euro filter (smooth while
the aim moves slowly, no lag when it moves fast). Every 3 s the log says where the runtime puts both aims and their
location flags (`VR: aims: ...`; 0xf is fully tracked, 0x7 orientation only), and it says when a controller is found
more than 10 cm from where it was held.

The mouse works on the lobby's screen as in the world: the game's sprite cursor stands in for a hardware one (the
headset cannot show the system's arrow) and the mouse is kept in the window.

## Working without wearing the headset

`scripts/vr/sim.sh` runs any command against a virtual headset: a Monado build's "remote" driver (no hardware is
touched) with Monado's compositor drawing both eyes into a desktop window. `scripts/vr/shot.sh out.png` grabs that
window. Only the command run through `sim.sh` sees Monado; the system's runtime is not changed. The service and the
command get a runtime directory of their own (for Monado's IPC socket), so this works beside a Monado already
running for the real headset.

    MONADO_BUILD=/path/to/monado/build scripts/vr/sim.sh target/release/vana-client vr-check
    MONADO_BUILD=/path/to/monado/build FFXI_VR=1 scripts/vr/sim.sh target/release/vana-client play

The remote driver's controllers (Index-type) are driven by `scripts/vr/controllers.py` while such a run is up, over
the driver's socket: `scripts/vr/controllers.py left.a=1 wait:0.3 left.a=0 left.stick=0,-1 wait:1 left.stick=0,0`;
`right.aim=-43,41 right.trigger=1 wait:0.2 right.trigger=0` aims (yaw left positive, pitch up, degrees) and clicks;
`right.pos=0.3,-0.45,-0.3` moves the hand (metres from the head).

## What comes next

- **Polish (phase 2).** The laser reaching into the world (targeting), the stick scrolling the list under it,
  haptics, the upscaler's history per eye.
- Windows (the code builds there; the OpenXR loader DLL would ship with the client).
