# rust-only
# settings: status_mode=1
# settings: panel_tools=highlighter
# settings: highlighter_color=blue
# settings: mirror_pdf=0
# settings: shortcuts_enabled=1
# env: GRIMOIRE_SIM_ADDRS=en0=192.168.0.20
# Live view shows the highlighters' colours on a gray Kindle: while it is on, each highlight's pixels carry
# its stroke's colour into the frame the browsers are sent (live.colored: how many pixels of a rect are in
# colour), a stroke drawn before it started as well (the page is drawn again with them), and two strokes in
# two colours each in its own. Off, nothing is tagged. The panel itself stays gray.
wait 3600
tap library add
tap library add.new-notebook
wait 200
tap library paper.1
tap 1564 2254
wait 400
expect screen is editor
# the highlighter, from its quick-size card
touch down 1768 466
wait 700
touch up 1768 466
wait 200
tap panel quicksize.3
wait 200
pen line 300 520 1300 540 40 0.7 0.7
wait 600
pen leave
expect editor.stroke_color is blue
expect live.colored.200.450.1200.150 is -1
# Live view on (from the Share sheet), back to the notebook
key 1 0
wait 400
expect screen is library
tap library add
tap library add.share
wait 300
tap share live
wait 300
expect live.pairing is 1
tap share done
wait 300
expect live.on is 1
tap library card.1
wait 600
expect screen is editor
expect live.colored.200.450.1200.150 not 0
expect live.colored.0.900.1860.300 is 0
# A yellow one beside it: in colour too
touch down 1768 466
wait 700
touch up 1768 466
wait 200
tap panel quicksize.yellow
wait 200
tap panel quicksize.3
wait 200
pen line 300 1000 1300 1020 40 0.7 0.7
wait 600
pen leave
expect editor.stroke_color is yellow
expect live.colored.200.930.1200.150 not 0
expect live.colored.200.450.1200.150 not 0
shot 01-live-colours
