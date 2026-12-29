# Glossary

Code, documents and commit messages use these words with these meanings only.

| Word | Meaning in this project |
| ---- | ----------------------- |
| Access | The right to use one thing. A run has access to objects, and a program has access to parts of the kernel, for example a connection. |
| Adapter | A layer that lets programs for Unix run on Quipu |
| Bootloader | The program that loads the kernel into memory at the start |
| Change | One saved step from an old version to a new version, with the run that made it |
| Conflict | A place that the undone program and a later run changed in different ways |
| Connection | The access that sends messages to one port |
| Driver | A separate program that controls one device |
| Header | The block on the disk that says where the last complete save is |
| Home folder | The folder with all files of the user. Each name in a command starts there. |
| In effect | A run is in effect when no undo that is itself in effect takes it back |
| IOMMU | Hardware that limits which memory a device can read and write |
| Kernel | The only part with full rights to the processor and memory |
| Launcher | The service that starts programs and gives them their access |
| Mark | The number that the kernel puts on each message from one connection. For a program, it is the number of its run. |
| Message | The only way for two programs to speak to each other, through the kernel |
| Microkernel | A small kernel. Drivers and services are separate programs. |
| Notice | A message without an answer, for example for an interrupt |
| Object | A file, folder or setting, with a number that never changes |
| Port | The place where a program receives messages |
| Program card | A short text in each program that says which access it needs |
| Record | The list of all changes and of the runs that made them |
| Redo | The undo of an undo. The changes of the undone run come back, and later work stays. |
| Run | One start of a program, or one command of the shell that changes something. It has its own number. |
| Save | One change that is complete and safe on the disk |
| Setting | One value with a name, for example `format/width`. The store keeps it in the same way as a file. |
| Shell | The program in which you type commands |
| Spike | A small test program that answers one question. Its code is not kept. |
| Start image | The file that QEMU starts. It has the bootloader, the kernel and the programs. |
| Store | The service that keeps all objects, versions and the record |
| Terminal | The service that shows text on the screen and gives the keys to a program |
| Undo | A new change that removes the changes of one run and keeps later work |
| Version | The full contents of an object at one time |
| virtio | A standard for simple and fast devices in a virtual machine |
