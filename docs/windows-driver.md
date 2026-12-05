# The TI-Nspire driver on Windows, by hand

SP-Link talks to a TI-Nspire through Microsoft's WinUSB driver, which is part of
Windows. A TI-Nspire CX II usually gets it by itself. An original TI-Nspire CX
(and sometimes a CX II, on a PC with TI's software) needs it set once: SP-Link's
**Install driver** button does that. If the button doesn't work on your PC, you
can do the same in Device Manager. You need an administrator's rights.

While the calculator uses WinUSB, TI's own software can't see it. You can switch
back at any time (see the end).

## If the calculator is under "Other devices"

The calculator has no driver yet (TI's software was never installed).

1. Plug in the calculator and turn it on.
2. Right-click **Start**, then **Device Manager**.
3. Under **Other devices**, right-click **TI-Nspire(tm) Handheld**, then
   **Update driver**.
4. **Browse my computer for drivers**, then **Let me pick from a list of
   available drivers on my computer**.
5. Choose **Universal Serial Bus devices** (not "Universal Serial Bus
   controllers"), then **Next**.
6. Choose Manufacturer **WinUsb Device** and Model **WinUsb Device**, then
   **Next**. Answer **Yes** to the warning.
7. Unplug the calculator, plug it back in, and open SP-Link.

## If the calculator is under "Universal Serial Bus controllers"

TI's driver has it (TI-Nspire(TM) Handheld Device). Device Manager only offers
drivers of that same kind, so WinUSB isn't in its list. Use SP-Link's **Install
driver** button, which can switch it directly. To do it by hand you have to take
TI's driver off the PC first, after which TI's software won't see the calculator
until you install TI's software again:

1. Open **Terminal (Admin)** (right-click **Start**).
2. Find TI's TI-Nspire driver package:

   ```
   Select-String -Path C:\Windows\INF\oem*.inf -Pattern 'VID_0451&PID_E012' -List | Select-Object Filename
   ```

   (For a CX II, use `PID_E022`.)
3. Delete each file it lists, for example:

   ```
   pnputil /delete-driver oem93.inf /uninstall /force
   ```
4. Unplug the calculator and plug it back in. It appears under **Other
   devices**: follow the steps above.

## Switching back to TI's driver

In SP-Link, click **TI driver…** (it appears when TI's driver is on the PC).
Or in Device Manager: right-click the calculator (under **Universal Serial Bus
devices**), **Update driver**, **Browse my computer for drivers**, **Let me pick
from a list**, and choose TI's **TI-Nspire(TM) Handheld Device**. If TI's driver
isn't in the list, install TI's software again.
