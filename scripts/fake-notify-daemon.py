# a fake org.freedesktop.Notifications daemon for scripts/notify-roundtrip.sh: prints one NOTIFY line per popup to stderr
# modes: click (the popup is clicked), expire (it times out), nocap (no actions capability), other (a wrong action name)
# needs python-gobject (import gi) and a session bus (run it under dbus-run-session)
import sys
import gi
gi.require_version('Gio', '2.0')
from gi.repository import Gio, GLib

MODE = sys.argv[1]
XML = """<node><interface name='org.freedesktop.Notifications'>
<method name='GetCapabilities'><arg type='as' direction='out'/></method>
<method name='GetServerInformation'><arg type='s' direction='out'/><arg type='s' direction='out'/><arg type='s' direction='out'/><arg type='s' direction='out'/></method>
<method name='Notify'><arg type='s' direction='in'/><arg type='u' direction='in'/><arg type='s' direction='in'/><arg type='s' direction='in'/><arg type='s' direction='in'/><arg type='as' direction='in'/><arg type='a{sv}' direction='in'/><arg type='i' direction='in'/><arg type='u' direction='out'/></method>
<method name='CloseNotification'><arg type='u' direction='in'/></method>
<signal name='NotificationClosed'><arg type='u'/><arg type='u'/></signal>
<signal name='ActionInvoked'><arg type='u'/><arg type='s'/></signal>
</interface></node>"""
loop = GLib.MainLoop()
conn = None
PATH = '/org/freedesktop/Notifications'
IFACE = 'org.freedesktop.Notifications'

def emit(name, args):
    conn.emit_signal(None, PATH, IFACE, name, args)

def on_call(c, sender, path, iface, method, params, inv):
    if method == 'GetCapabilities':
        caps = ['body'] if MODE == 'nocap' else ['body', 'actions']
        inv.return_value(GLib.Variant('(as)', (caps,)))
    elif method == 'GetServerInformation':
        inv.return_value(GLib.Variant('(ssss)', ('mock', 'test', '1', '1.2')))
    elif method == 'Notify':
        a = params.unpack()
        print('NOTIFY app=%r summary=%r body=%r actions=%r timeout=%r' % (a[0], a[3], a[4], a[5], a[7]), file=sys.stderr, flush=True)
        inv.return_value(GLib.Variant('(u)', (7,)))
        if MODE == 'click':
            GLib.timeout_add(300, lambda: (emit('ActionInvoked', GLib.Variant('(us)', (7, 'default'))), emit('NotificationClosed', GLib.Variant('(uu)', (7, 2))), False)[2])
        elif MODE == 'other':
            GLib.timeout_add(300, lambda: (emit('ActionInvoked', GLib.Variant('(us)', (7, 'evil\ndefault'))), emit('NotificationClosed', GLib.Variant('(uu)', (7, 2))), False)[2])
        else:
            GLib.timeout_add(300, lambda: (emit('NotificationClosed', GLib.Variant('(uu)', (7, 1))), False)[1])
    else:
        inv.return_value(None)

def on_bus(c, name):
    global conn
    conn = c
    c.register_object(PATH, Gio.DBusNodeInfo.new_for_xml(XML).interfaces[0], on_call, None, None)

Gio.bus_own_name(Gio.BusType.SESSION, IFACE, Gio.BusNameOwnerFlags.NONE, on_bus, lambda *a: print('READY', flush=True), lambda *a: loop.quit())
loop.run()
