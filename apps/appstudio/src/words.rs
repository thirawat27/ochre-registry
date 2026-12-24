//! The words of the language: what they are called, how they are written, and what they do.

use crate::basic::Sort;

/// The calls of the modules `ochre.window`, `ochre.dialog` and `ochre.system` that programs from
/// here use, with their fewest and most arguments. The signs at the ends belong to the names.
pub const CALLS: &[(&str, usize, usize)] = &[
    ("Dialog_Ask&", 1, 2),
    ("Dialog_Cancelled&", 0, 0),
    ("Dialog_Input$", 1, 3),
    ("Dialog_Message", 1, 2),
    ("Dialog_OpenFile$", 1, 3),
    ("Dialog_SaveFile$", 1, 3),
    ("System_DataFolder$", 0, 0),
    ("System_Language$", 0, 0),
    ("System_Notify", 1, 2),
    ("System_Open&", 1, 1),
    ("System_ReadFile$", 1, 1),
    ("System_Start&", 1, 2),
    ("System_WriteFile", 2, 2),
    ("Window_AddItem", 2, 2),
    ("Window_Button&", 1, 2),
    ("Window_CheckBox&", 1, 2),
    ("Window_Choice&", 2, 3),
    ("Window_Enable", 2, 2),
    ("Window_Event$", 0, 0),
    ("Window_Items$", 1, 1),
    ("Window_Label&", 1, 1),
    ("Window_List&", 2, 4),
    ("Window_Menu&", 2, 2),
    ("Window_Number&", 4, 5),
    ("Window_Open", 1, 4),
    ("Window_Page&", 1, 1),
    ("Window_Picture&", 1, 3),
    ("Window_Place", 5, 5),
    ("Window_Progress&", 1, 2),
    ("Window_SetItems", 2, 2),
    ("Window_SetStyle", 2, 4),
    ("Window_SetText", 2, 2),
    ("Window_SetValue", 2, 2),
    ("Window_Show", 2, 2),
    ("Window_ShowPage", 1, 1),
    ("Window_ShowTabs", 1, 1),
    ("Window_Slider&", 4, 5),
    ("Window_Switch&", 1, 2),
    ("Window_Text$", 1, 1),
    ("Window_TextField&", 1, 3),
    ("Window_Timer&", 1, 1),
    ("Window_Toast", 1, 1),
    ("Window_Value#", 1, 1),
    ("Window_Wait&", 0, 0),
];

/// A word, how it is written, and what it does, in English for `tr`.
pub const HELP: &[(&str, &str, &str)] = &[
    ("ABS", "ABS(x)", "x without its sign."),
    ("AND", "IF a > 1 AND b > 1 THEN", "Yes if both are."),
    ("AS", "DIM x AS LONG", "Says what a variable holds: LONG, DOUBLE, STRING ..."),
    ("ASC", "ASC(text$)", "The number of the first byte of a text."),
    ("BEEP", "BEEP", "Makes a short sound."),
    ("CALL", "CALL hello", "Runs a SUB. The word can be left out."),
    ("CASE", "CASE 1, 2", "One of the possibilities in SELECT CASE."),
    ("CATCH", "CATCH e", "What to do if something in TRY goes wrong."),
    ("CHR$", "CHR$(34)", "The character with a number. 34 is \" and 10 begins a new line."),
    ("CIRCLE", "CIRCLE (x, y), radius, color", "Draws a circle."),
    ("CLOSE", "CLOSE #1", "Closes a file."),
    ("CLS", "CLS", "Empties the screen."),
    ("COLOR", "COLOR 14, 1", "The color of the letters and behind them."),
    ("CONST", "CONST MOST = 10", "A name for something that never changes."),
    ("COS", "COS(x)", "The cosine of an angle in radians."),
    ("DATA", "DATA 1, 2, 3", "Values in the program, for READ."),
    ("DATE$", "DATE$", "Today, as month-day-year."),
    ("DIM", "DIM names(1 TO 10) AS STRING", "Makes a variable, or many with one name."),
    ("DO", "DO WHILE x < 3 ... LOOP", "Repeats until the condition is over."),
    ("DOUBLE", "DIM x AS DOUBLE", "A number with 15 digits, and with a point."),
    ("ELSE", "ELSE", "What to do if the condition is not true."),
    ("ELSEIF", "ELSEIF x = 2 THEN", "Another condition if the one before is not true."),
    ("END", "END IF, END SUB, END", "Ends a block, or the program."),
    ("ENVIRON$", "ENVIRON$(\"HOME\")", "Something that the system tells programs."),
    ("EOF", "EOF(1)", "Whether the end of a file is reached."),
    ("EXIT", "EXIT DO, EXIT FOR, EXIT SUB", "Leaves a loop or a procedure at once."),
    ("FOR", "FOR i = 1 TO 10 ... NEXT", "Repeats and counts."),
    ("FREEFILE", "FREEFILE", "A number for a file that is not in use."),
    ("FUNCTION", "FUNCTION twice (x) ... END FUNCTION", "A procedure with a result: twice = x * 2."),
    ("GET", "GET #1, , text$", "Reads from a file that is open."),
    ("GOSUB", "GOSUB place", "Jumps to a place and comes back with RETURN."),
    ("GOTO", "GOTO place", "Jumps to a place."),
    ("HEX$", "HEX$(255)", "A number written with the digits 0 to F."),
    ("IF", "IF x > 3 THEN ... END IF", "Does something only if the condition is true."),
    ("INKEY$", "INKEY$", "The key that was pressed, or nothing."),
    ("INPUT", "INPUT \"Name\"; n$", "Asks for something in the Terminal."),
    ("INSTR", "INSTR(text$, part$)", "Where a part is in a text, or 0."),
    ("INT", "INT(x)", "The whole number below x."),
    ("INTEGER", "DIM x AS INTEGER", "A whole number up to 32767."),
    ("KILL", "KILL file$", "Deletes a file."),
    ("LCASE$", "LCASE$(text$)", "In small letters, only the English ones."),
    ("LEFT$", "LEFT$(text$, 3)", "The first bytes. Utf8_Left counts characters."),
    ("LEN", "LEN(text$)", "How many bytes a text has. Utf8_Len counts characters."),
    ("LET", "LET x = 1", "Sets a variable. The word can be left out."),
    ("LINE", "LINE (x1, y1)-(x2, y2), color", "Draws a line. LINE INPUT reads a line of a file."),
    ("LOCATE", "LOCATE 3, 10", "Where PRINT writes next: row and column."),
    ("LOG", "LOG(x)", "The natural logarithm."),
    ("LONG", "DIM x AS LONG", "A whole number up to 2147483647."),
    ("LOOP", "LOOP UNTIL x > 3", "The end of DO."),
    ("LTRIM$", "LTRIM$(text$)", "Without spaces at the beginning."),
    ("MID$", "MID$(text$, 2, 3)", "Three bytes, beginning with the second."),
    ("MKDIR", "MKDIR folder$", "Makes a folder."),
    ("MOD", "10 MOD 3", "What is left after dividing whole numbers."),
    ("NEXT", "NEXT", "The end of FOR."),
    ("NOT", "NOT x", "Turns yes, which is -1, into no, which is 0."),
    ("ON", "ON ERROR GOTO place", "Where to go on after a mistake."),
    ("OPEN", "OPEN file$ FOR INPUT AS #1", "Opens a file: INPUT, OUTPUT, APPEND or BINARY."),
    ("OPTION", "OPTION _EXPLICIT", "Every variable then needs its DIM."),
    ("OR", "IF a > 1 OR b > 1 THEN", "Yes if one of them is."),
    ("PAINT", "PAINT (x, y), color", "Fills an area."),
    ("PLAY", "PLAY \"MB O4 C E G\"", "Plays notes. MB goes on with the program meanwhile."),
    ("PRINT", "PRINT \"Hello\"; x", "Writes something. In App Studio it appears below."),
    ("PSET", "PSET (x, y), color", "Draws a point."),
    ("RANDOMIZE", "RANDOMIZE TIMER", "Other random numbers each time."),
    ("READ", "READ x", "Takes the next value of DATA."),
    ("REDIM", "REDIM names(1 TO n) AS STRING", "Changes how many a variable holds."),
    ("REM", "REM text", "A note. ' does the same."),
    ("RIGHT$", "RIGHT$(text$, 3)", "The last bytes. Utf8_Right counts characters."),
    ("RND", "INT(RND * 6) + 1", "A random number from 0 up to 1; here one from 1 to 6."),
    ("RTRIM$", "RTRIM$(text$)", "Without spaces at the end."),
    ("SCREEN", "SCREEN _NEWIMAGE(640, 480, 32)", "A window to draw in."),
    ("SELECT", "SELECT CASE x ... END SELECT", "Chooses one of several possibilities."),
    ("SGN", "SGN(x)", "-1, 0 or 1: the sign of x."),
    ("SHARED", "DIM SHARED x AS LONG", "The variable is there in every procedure."),
    ("SHELL", "SHELL \"ls\"", "Runs a line of the Terminal."),
    ("SIN", "SIN(x)", "The sine of an angle in radians."),
    ("SINGLE", "DIM x AS SINGLE", "A number with 7 digits, and with a point."),
    ("SLEEP", "SLEEP 1", "Waits for so many seconds."),
    ("SOUND", "SOUND 440, 18", "A tone: its frequency and how long."),
    ("SPACE$", "SPACE$(5)", "So many spaces."),
    ("SQR", "SQR(x)", "The square root."),
    ("STEP", "FOR i = 10 TO 0 STEP -1", "How much FOR counts on each time."),
    ("STR$", "STR$(x)", "A number as text, with a space before it."),
    ("STRING$", "STRING$(5, \"-\")", "The same character many times."),
    ("STRING", "DIM x AS STRING", "A text."),
    ("SUB", "SUB hello (who$) ... END SUB", "A procedure with a name of its own."),
    ("SWAP", "SWAP a, b", "Exchanges two variables."),
    ("SYSTEM", "SYSTEM", "Ends the program and closes its window."),
    ("TAN", "TAN(x)", "The tangent of an angle in radians."),
    ("THEN", "IF x THEN y", "What follows the condition of IF."),
    ("TIME$", "TIME$", "The time, as 18:30:00."),
    ("TIMER", "TIMER", "Seconds since midnight."),
    ("TO", "FOR i = 1 TO 10", "From one number to another."),
    ("TRY", "TRY ... CATCH e ... END TRY", "Goes on in CATCH if something goes wrong."),
    ("TYPE", "TYPE point ... END TYPE", "A kind of variable with several things in it."),
    ("UBOUND", "UBOUND(names)", "The last number of a variable with many values."),
    ("UCASE$", "UCASE$(text$)", "In capital letters, only the English ones."),
    ("UNTIL", "LOOP UNTIL x > 3", "Repeats until the condition is true."),
    ("VAL", "VAL(text$)", "The number at the beginning of a text."),
    ("WHILE", "DO WHILE x < 3", "Repeats while the condition is true."),
    ("WRITE", "WRITE #1, a, b", "Writes values with commas between them."),
    ("_CLIPBOARD$", "_CLIPBOARD$ = text$", "What was copied."),
    ("_CONTINUE", "_CONTINUE", "Goes to the next turn of a loop."),
    ("_FILEEXISTS", "_FILEEXISTS(file$)", "Whether a file is there."),
    ("_LIMIT", "_LIMIT 60", "No more than so many turns of a loop in a second."),
    ("_TITLE", "_TITLE \"Hello\"", "The title of a window to draw in."),
    ("_TOSTR$", "_TOSTR$(x)", "A number as text."),
    ("_TRIM$", "_TRIM$(text$)", "Without spaces at both ends."),
    ("Dialog_Ask&", "Dialog_Ask&(text$, title$)", "Asks a question with Yes and No; -1 for yes."),
    ("Dialog_Cancelled&", "Dialog_Cancelled&", "-1 if the last question was closed without an answer."),
    ("Dialog_Input$", "Dialog_Input$(text$, title$, usual$)", "Asks for a line of text."),
    ("Dialog_Message", "Dialog_Message text$, title$", "Shows a text with an OK button."),
    ("Dialog_OpenFile$", "Dialog_OpenFile$(title$, \"png jpg\")", "Lets the user choose a file."),
    ("Dialog_SaveFile$", "Dialog_SaveFile$(title$, name$)", "Lets the user choose where to save."),
    ("System_DataFolder$", "System_DataFolder$", "The folder for files of this app. It ends in /."),
    ("System_Language$", "System_Language$", "\"th\" or \"en\", as in Settings."),
    ("System_Notify", "System_Notify title$, text$", "Shows a notification."),
    ("System_Open&", "System_Open&(what$)", "Opens a file, a folder or a web address."),
    ("System_ReadFile$", "System_ReadFile$(path$)", "All of a file as text."),
    ("System_Start&", "System_Start&(program$, given$)", "Starts a program and does not wait for it."),
    ("System_WriteFile", "System_WriteFile path$, text$", "Makes or replaces a file."),
    ("Window_AddItem", "Window_AddItem list, text$", "One more row at the end of a list."),
    ("Window_Button&", "Window_Button&(text$, main)", "Makes a button. -1 at the end for the main one."),
    ("Window_CheckBox&", "Window_CheckBox&(text$, on)", "Makes a check box."),
    ("Window_Choice&", "Window_Choice&(name$, items$, chosen)", "Makes a menu to choose from."),
    ("Window_Enable", "Window_Enable button1, 0", "0 makes something gray, -1 usable again."),
    ("Window_Event$", "Window_Event$", "What happened: \"click\", \"change\", \"enter\" ..."),
    ("Window_Items$", "Window_Items$(list1)", "All rows, with CHR$(10) between them."),
    ("Window_Label&", "Window_Label&(text$)", "Makes a text."),
    ("Window_List&", "Window_List&(name$, items$, chosen, height)", "Makes a list to choose from."),
    ("Window_Menu&", "Window_Menu&(title$, items$)", "Makes a menu in the title bar."),
    ("Window_Number&", "Window_Number&(name$, value, low, high, step)", "Makes a field for a number."),
    ("Window_Open", "Window_Open title$, width, height, resizable", "Makes the window. It comes before everything else."),
    ("Window_Page&", "Window_Page&(title$)", "Begins a new page."),
    ("Window_Picture&", "Window_Picture&(file$, width, height)", "Makes a picture."),
    ("Window_Place", "Window_Place id, x, y, width, height", "Where something stands on its page."),
    ("Window_Progress&", "Window_Progress&(name$, percent)", "Makes a bar from 0 to 100."),
    ("Window_SetItems", "Window_SetItems list1, items$", "Other rows for a list."),
    ("Window_SetStyle", "Window_SetStyle label1, size, bold, color", "How the letters of a label look."),
    ("Window_SetText", "Window_SetText label1, text$", "Shows another text."),
    ("Window_SetValue", "Window_SetValue slider1, 50", "Sets a number, a switch or what is chosen."),
    ("Window_Show", "Window_Show label1, 0", "0 hides something, -1 shows it."),
    ("Window_ShowPage", "Window_ShowPage page2", "Shows a page."),
    ("Window_ShowTabs", "Window_ShowTabs 0", "0 takes the tabs of the pages away."),
    ("Window_Slider&", "Window_Slider&(name$, value, low, high, step)", "Makes a slider."),
    ("Window_Switch&", "Window_Switch&(text$, on)", "Makes a switch."),
    ("Window_Text$", "Window_Text$(field1)", "The text of a part."),
    ("Window_TextField&", "Window_TextField&(name$, text$, \"lines\")", "Makes a text field; \"lines\" for a large one."),
    ("Window_Timer&", "Window_Timer&(seconds)", "Something happens again and again; 0 stops it."),
    ("Window_Toast", "Window_Toast text$", "Shows a text for a moment."),
    ("Window_Value#", "Window_Value#(slider1)", "The number of a part; -1 for a switch that is on."),
    ("Window_Wait&", "Window_Wait&", "Waits until something happens and tells what it was."),
    ("WINDOW_CLOSED", "CASE WINDOW_CLOSED", "The user closed the window."),
    ("Utf8_Len", "Utf8_Len(text$)", "How many characters a text has."),
    ("Utf8_Left", "Utf8_Left(text$, 3)", "The first characters."),
    ("Utf8_Right", "Utf8_Right(text$, 3)", "The last characters."),
    ("Utf8_Mid", "Utf8_Mid(text$, 2, 3)", "Characters in the middle of a text."),
    ("Str_Replace", "Str_Replace(text$, a$, b$)", "Every a$ becomes b$."),
    ("Http_Get", "Http_Get(address$)", "Gets something from the internet."),
    ("Http_Status", "Http_Status", "How it went: 200 is good."),
    ("Json_Parse", "Json_Parse(text$)", "Reads an answer from the internet."),
    ("Json_Str", "Json_Str(root, \"main.temp\")", "One thing out of it."),
];

/// Words of BASIC without help here.
const MORE: &[&str] = &[
    "ACCESS", "ANY", "APPEND", "ATN", "BASE", "BINARY", "BLOAD", "BSAVE", "BYVAL", "CDBL", "CHAIN", "CHDIR", "CINT", "CLEAR", "CLNG", "COM", "COMMAND", "COMMON", "CSNG",
    "CSRLIN", "CVD", "CVI", "CVL", "CVS", "DECLARE", "DEF", "DEFDBL", "DEFINT", "DEFLNG", "DEFSNG", "DEFSTR", "DRAW", "EACH", "ENUM", "EQV", "ERASE", "ERDEV", "ERL", "ERR", "ERROR",
    "EXP", "FIELD", "FILEATTR", "FILES", "FIX", "FN", "FRE", "IMP", "IN", "INP", "IOCTL", "IS", "KEY", "LBOUND", "LIST", "LOC", "LOCK", "LOF", "LPOS", "LPRINT", "LSET", "MKD",
    "MKI", "MKL", "MKS", "NAME", "OCT", "OFF", "OUT", "OUTPUT", "PALETTE", "PCOPY", "PEEK", "PEN", "PMAP", "POINT", "POKE", "POS", "PRESET", "PUT", "RANDOM", "RESET", "RESTORE",
    "RESUME", "RETURN", "RMDIR", "RSET", "RUN", "SADD", "SEEK", "SEG", "SPC", "STATIC", "STICK", "STOP", "STRIG", "TAB", "TROFF", "TRON", "UEVENT", "UNLOCK", "USING", "VARPTR",
    "VARSEG", "VIEW", "WAIT", "WEND", "WIDTH", "WINDOW", "XOR", "CLASS", "ME", "NEW", "EXTENDS", "OPTIONAL", "THROW", "FINALLY", "EVERYCASE",
];

/// Names that programs from here use themselves.
const OWN: &[&str] =
    &["Say", "Several", "problem", "Number", "Fixed", "Money", "RoundTo", "Smaller", "Larger", "Today", "ListAdd", "ListWithout", "ListWith", "ListItem", "ListCount", "Fetch", "FromJson", "ReadFile", "Remember", "Recall", "found", "answer", "LastError"];

fn plain(word: &str) -> &str {
    word.trim_end_matches(['$', '&', '#', '%', '!'])
}

fn is_word(word: &str) -> bool {
    HELP.iter().any(|h| plain(h.0).eq_ignore_ascii_case(word) && !h.0.contains(char::is_lowercase)) || MORE.iter().any(|m| m.eq_ignore_ascii_case(word))
}

/// Whether nothing in a design can be called this.
pub fn is_reserved(name: &str) -> bool {
    is_word(name) || OWN.iter().any(|o| o.eq_ignore_ascii_case(name)) || (name.len() > 4 && name[..4].eq_ignore_ascii_case("turn") && name[4..].bytes().all(|b| b.is_ascii_digit()))
}

/// How a word is colored, if it is one of the language.
pub fn sort(word: &str) -> Option<Sort> {
    let module = ["Window_", "Dialog_", "System_", "Utf8_", "Str_", "Http_", "Json_"].iter().any(|m| word.get(..m.len()).is_some_and(|w| w.eq_ignore_ascii_case(m)));
    if module {
        Some(Sort::Window)
    } else if word.starts_with('$') || (word.len() > 1 && word.starts_with('_')) || is_word(word) {
        Some(Sort::Word)
    } else {
        None
    }
}

/// How a word is written and what it does.
pub fn help(word: &str) -> Option<&'static (&'static str, &'static str, &'static str)> {
    HELP.iter().find(|h| plain(h.0).eq_ignore_ascii_case(plain(word)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_call_has_its_help() {
        for (name, ..) in CALLS {
            assert!(HELP.iter().any(|h| h.0 == *name), "{name}");
        }
        for h in HELP.iter().filter(|h| ["Window_", "Dialog_", "System_"].iter().any(|m| h.0.starts_with(m))) {
            assert!(CALLS.iter().any(|c| c.0 == h.0), "{}", h.0);
        }
        assert_eq!(help("left").map(|h| h.0), Some("LEFT$"));
        assert!(is_reserved("Print") && is_reserved("say") && is_reserved("turn2") && !is_reserved("total") && !is_reserved("turns"));
    }
}
