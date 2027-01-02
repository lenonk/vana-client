## Skinned models no look holds leave the GPU (ours, 2026-12-26)

The renderer keeps each look's skinned model (its vertices and its textures with mips) so that a look worn again is
drawn at once. It kept them until the zone changed. The loaded looks (`World::models`) are cut back to 96 as new ones
load, but a look dropped there and loaded again is a new model, so it went up again beside its old copy. Ours, not
retail's (a cache policy): each time a look is loaded, the renderer now lets go of the models of looks that are neither
loaded nor on an actor, as its model or as the one it is changing to (`ZoneRenderer::retain_models`).

An actor's own hold on its model is not touched, so what is on the screen stays. A model still going up is kept until
the next look loads. The posing code's hold on each look (`GpuAnim::sources`) still lasts until the zone changes: the
client's own copy of it, its motions on the GPU and, with material maps on, its maps there too. Only the model's
vertices and images go.

Measured on Linux before the change: 70 minutes in one zone, with gear changed around each spell and weapon skill, took
the models on the GPU from 3 to 409 (2,556 MB) while 9 were worn, and an 8 GB card ran out of memory.

Checked by a test on two looks (`retained_models_stay`): the kept one stays, the other goes and goes up again when asked
for, and one going up is left alone.
