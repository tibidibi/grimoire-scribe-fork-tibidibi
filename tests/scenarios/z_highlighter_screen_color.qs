# settings: status_mode=1
# The highlighter in colour on a colour panel (GRIMOIRE_SIM_COLOR=1: a simulated Scribe Colorsoft at
# 32 bpp, packed by fbpack as display_fbink does): yellow highlighter ink (the pen button's,
# side_button=2) shows in colour once its grays settle, the ballpoint line beside it stays gray, undo
# takes the colour away and redo brings it back, and the colour follows the page when it is zoomed.
# env: GRIMOIRE_SIM_COLOR=1
# settings: side_button=2
# settings: highlighter_color=yellow
# settings: mirror_pdf=0
# rust-only
wait 300
expect settings.highlighter_color is yellow
tap library add
tap library add.new-notebook
wait 200
tap library paper.1
tap 1564 2254
wait 400
expect screen is editor
pen line 300 700 1300 720 60 0.6 0.6
side on
pen line 300 1000 1300 1000 60 0.6 0.6
side off
wait 1500
shot 01-yellow-highlight
expect display.color.300.660.1000.100 is 0
expect display.color.300.960.1000.80 not 0
expect display.color.0.0.1860.200 is 0
tap panel undo
wait 1500
expect editor.strokes is 1
expect display.color.300.960.1000.80 is 0
tap panel redo
wait 1500
expect editor.strokes is 2
expect display.color.300.960.1000.80 not 0
# Zoomed in around the highlight: still in colour, at its new size
pinch 800 1000 300 600 6
wait 1500
shot 02-zoomed
expect display.color.0.900.1860.200 not 0
expect editor.zoom not 1.00
