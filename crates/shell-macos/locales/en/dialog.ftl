# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

dialog-cancel = Cancel
dialog-delete-button = Delete
dialog-add-project-button = Add Project
dialog-add-project-message = Choose the folder agents will work in.
dialog-remove-project-title = Remove “{ $name }” from Redshift?
dialog-remove-project-message =
    { $count ->
        [one] Its task is deleted from Redshift. The folder itself is not touched.
       *[other] Its { $count } tasks are deleted from Redshift. The folder itself is not touched.
    }
dialog-remove-project-button = Remove
dialog-delete-task-title = Delete “{ $title }”?
dialog-delete-task-message = The conversation is deleted from Redshift. Changes the agent made to files stay.
dialog-delete-bot-title = Delete the bot “{ $name }”?
dialog-delete-bot-message = Its tasks stay and go on without its instructions.
dialog-quit-title =
    { $count ->
        [one] An agent is still working. Quit anyway?
       *[other] { $count } agents are still working. Quit anyway?
    }
dialog-quit-message = Their current work is stopped. The conversations are kept.
dialog-quit-button = Quit
