# client-mods

Upload the `.jar` files for **Blitz Client** here (Add file > Upload files, on GitHub).

The launcher reads this folder by itself. You do not need to make a release or a new launcher build:

* a jar you add is installed into the game,
* a jar you replace (same file name, new content) is updated,
* a jar you delete is removed from the game.

This happens every time Play is pressed, and every few minutes while the launcher is open and the game is closed.

Optional: a file called `minecraft-version.txt` with one line, for example `1.21.11`, sets the Minecraft version
the client plays. Without it the launcher uses 1.21.11. If you put Fabric API in this folder yourself, the launcher
uses yours instead of downloading one.

Other files in this folder (like this README) are ignored.
