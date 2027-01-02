## Decoded pixels go once the GPU has the image (ours, 2027-01-01)

A DXT image is held as its blocks, and as decoded RGBA once something asks for that: every image while Textures is
Full (config-tool 0018 = 2), or without BC support, and every effect image, whose alpha the renderer reads. The
decoded copy, four to eight times the blocks, stayed for as long as the model or effect file was loaded. `TexUp::step`
and the effects renderer now let go of it once level 0 is up (`Texture::release_rgba`), and `Texture::rgba` decodes it
again if the image goes up again, as in the next zone's renderer. Images without blocks (palettized, 24- and 32-bit)
keep their pixels: nothing else could give them back. What the GPU is sent does not change.

An image that goes up again as pixels (the models still held after a zone change) is decoded a band of rows at a time on
the render thread, each band's decode taken from the frame's copies like its bytes (`Gpu::spend`), and the bands are not
kept. An image part way up goes on in the form it started in when Textures is changed meanwhile; before, it took the
new setting's form into the old one's texture. An effect image drawn in two ways (say as a specular map, then on a mesh)
is decoded whole again for the second, in that frame: how many are was not counted.

Measured on macOS with allocation stacks, before the change and 30 minutes into a session with Textures at Full: 781
MB of the client's 2.4 GB of heap was decoded pixels of models and effects. On 500 model images sent uncompressed, 284
MB of decoded pixels goes to none, and decoding one again takes 1.4 ms at worst. Checked by tests of the decode after
a release (`released_pixels_decode_again`), of an upload (`upload_lets_go_of_the_pixels`) and of the bands
(`bands_are_decoded_as_they_go`).
