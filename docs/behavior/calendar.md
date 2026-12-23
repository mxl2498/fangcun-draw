# Calendar

Object > Insert > Calendar opens a dialog that builds a calendar from
tables (#4662):

- Year (this year at first) and Months: the whole year or one month.
- Months across: how many months stand side by side for a whole year (3 at
  first, so 4 rows).
- Week starts on: Monday or Sunday.
- Language of the month and day names: the program's own language at
  first, or any of the languages the program is translated into.
- Day cell (8 mm, square), text size (9 pt) and font (Arial).
- Sunday colour (red), and "Saturdays in the same colour".
- Lines round the days: cell borders on or off.

Each month is one table: the month name merged across the top row (with
the year when a single month is made), the day names, then one row per
week. A whole year gets the year as a title above the months. OK puts
the calendar in the middle of the page as one group named "Calendar",
selected, in one undo step; ungroup it to edit a month as an ordinary
table. The dialog keeps its settings for the next calendar
(`ui::calendar::tests`). F1 opens the Tables help page.

More settings, all empty or off at first (D#5623):

- Font of the months: the font of the months' names and the year, by
  name; empty, they take the days' font.
- Holidays: days that take the Sunday colour every year, typed as
  day/month ("1/1, 25/12"; a dot or a dash works as the slash, commas,
  semicolons or spaces go between them). What is not a day of a month is
  left out.
- Text size follows the day cell: the text size is the one for a cell of
  8 mm and grows or shrinks with the day cell, so a calendar made with
  larger cells has larger text. A calendar fitted to the page or to the
  selection scales its text once, with its cells, either way
  (`ui::calendar::tests::the_text_follows_the_cell_and_holidays_and_title_font_are_set`).
