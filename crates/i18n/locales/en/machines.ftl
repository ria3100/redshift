# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

machines-unreadable = The list of machines cannot be read.
machines-unsaved = The list of machines could not be saved.
machines-connecting = Connecting
machines-reconnecting = Reconnecting
machines-connected = Connected
machines-late = Waiting for a response
machines-resting = Redshift was stopped on { $name }.
machines-failed = Cannot connect
machines-changed = The fingerprint of { $name } has changed
machines-unknown = The fingerprint of { $name } is not known
machines-not-safe = For safety, Redshift did not connect.
machines-changed-title = The fingerprint of “{ $name }” has changed
machines-changed-message = It changes when the machine is replaced or macOS is reinstalled. If you do not know why it changed, do not replace it: another machine may be posing as { $name }.
machines-unknown-title = Check the fingerprint of “{ $name }”
machines-unknown-message = There is no saved fingerprint to compare with, as after a change in the settings of ssh.
machines-users-command = The last fingerprint is in the file that ssh in Terminal uses, which Redshift does not change. Only if you know why it changed, run this in Terminal, then connect with ssh and check the fingerprint.
machines-users-no-command = The last fingerprint is in a file that ssh in Terminal uses, which Redshift does not change. Connect with ssh in Terminal to see which one, and check the fingerprint there.
machines-no-address = Check the address.
machines-listed = This machine is in the list already.
machines-other-key = The fingerprint is not the one from last time. For safety, Redshift did not connect. Connect with ssh in Terminal to check it.
machines-revoked = The settings of ssh say that the key of this machine must not be trusted any more.
machines-no-such-name = “{ $address }” cannot be found.
machines-no-answer = { $name } does not answer. Check that it is on, awake, and in the same network.
machines-not-listening = Turn on Remote Login in System Settings on { $name }.
machines-not-let-in = Set up an SSH key, so that no password is needed. To check, run “ssh { $address }” in Terminal.
machines-other = ssh could not connect: { $words }
machines-no-redshift = Redshift is not on { $name }. Put it in the Applications folder there.
machines-off = Turn on “Allow connections from other machines” in Redshift on { $name }.
machines-absent = Log in to { $name }. It can be used only while you are logged in there.
machines-starting = Redshift is starting on { $name }.
machines-silent = Redshift on { $name } does not answer.
machines-same = This is the Mac that you are using.
machines-version = Update Redshift on this Mac and on { $name } to the same version.
machines-refused = Redshift on { $name } refused the connection.
machines-too-long = It took too long to connect. Check whether an app asks you to allow the use of an SSH key.
machines-keys = The files with the fingerprints of machines cannot be used.
machines-here = Something went wrong on this Mac.
machines-goes-on = Work on { $name } goes on.
