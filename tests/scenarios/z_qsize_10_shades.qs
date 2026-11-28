# settings: status_mode=1
# settings: panel_tools=highlighter
# rust-only
# The highlighter's quick-size card has a second row of shades (Light, Medium, Dark): Medium is the default, a
# pick sets the pen's opacity and the card stays up; a stroke keeps the shade it was drawn with when the pen's
# shade changes after it. Under the shades, its colours: a pick is the setting Pen feel's Color row has, and
# each stroke keeps the colour it was drawn in.
wait 3600
tap library add
tap library add.new-notebook
wait 200
tap library paper.1
tap 1564 2254
wait 400
expect screen is editor
touch down 1768 466
wait 700
touch up 1768 466
wait 200
expect editor.quicksize is highlighter
expect editor.quicksize.mode is 1
tap panel quicksize.dark
wait 200
expect settings.highlighter.opacity_max is 1.0000
expect editor.quicksize is highlighter
expect editor.quicksize.mode is 2
# Its colours under the shades, as Pen feel's highlighter tab has them: a pick is saved and the card stays up
expect editor.quicksize.color is gray
tap panel quicksize.blue
wait 200
expect settings.highlighter_color is blue
expect editor.quicksize.color is blue
expect editor.quicksize is highlighter
expect editor.quicksize.mode is 2
shot 01-shades
tap panel quicksize.3
wait 200
expect editor.quicksize is 0
pen line 300 520 1300 540 40 0.7 0.7
wait 400
pen leave
expect editor.stroke_settings is highlighter
expect editor.stroke_color is blue
touch down 1768 466
wait 700
touch up 1768 466
wait 200
tap panel quicksize.light
wait 200
expect settings.highlighter.opacity_max is 0.4500
expect editor.quicksize.mode is 0
expect editor.stroke_settings is other
# A stroke keeps its colour too: the one drawn after Green is picked is green, the blue one stays blue
tap panel quicksize.green
wait 200
tap panel quicksize.3
wait 200
pen line 300 900 1300 920 40 0.7 0.7
wait 400
pen leave
expect editor.stroke_color is green
expect settings.highlighter_color is green
