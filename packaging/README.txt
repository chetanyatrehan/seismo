Seismo {{VERSION}} (portable)
==============================

A fast task manager for Windows that remembers what slowed your PC down.
Windows 10 or Windows 11, 64-bit. No admin rights needed.


Start
-----

Open seismo.exe. Nothing is installed. Keep the folder anywhere you like.

The first time, Windows may say "Windows protected your PC", because Seismo is
not code-signed yet. Click "More info", then "Run anyway". To check that the
download is the one published, compare its SHA-256 with SHA256SUMS.txt on the
release page. In PowerShell:

    Get-FileHash .\Seismo-{{VERSION}}-x64-portable.zip


Keys
----

    Ctrl+K   every command: pages, apps, Rewind, settings
    /        filter the live view
    1 to 4   Live, Rewind, Startup, Why slow?
    Enter    details of the selected app
    Del      end the selected app (Shift+Del: with its child processes)


Where Seismo keeps its data
---------------------------

    %APPDATA%\Seismo\settings.ini   settings
    %LOCALAPPDATA%\Seismo\          history for Rewind, and the list of Windows starts

Seismo works offline and sends nothing anywhere.


Remove the portable copy
------------------------

1. In Settings, turn off "Start with Windows" if you turned it on.
2. If you delayed startup apps, press "Undo delay" for each on the Startup page.
   (Or keep them: they work without Seismo.)
3. Quit Seismo from its icon next to the clock: right-click, Quit Seismo.
4. Delete this folder, and the two data folders above if you want.


License
-------

Seismo is open source under the MIT License: see LICENSE.txt.
The licenses of the open source software inside it: THIRD-PARTY-NOTICES.txt.
Source code and issues: https://github.com/chetanyatrehan/seismo
