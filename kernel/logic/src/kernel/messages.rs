// SPDX-License-Identifier: GPL-3.0-or-later

//! Ports, connections, messages and notices.

use ::messages::call::{CallError, Index, Message, NEVER, Output, Received, Rights};

use super::pool::Key;
use super::resources::{Access, MARKS_OF_PROGRAM, Mark, PORTS_OF_PROGRAM, Port, State};
use super::{CallResult, Kernel};
use crate::machine::Machine;
use crate::memory::ProgramId;

impl<M: Machine> Kernel<'_, M> {
    pub(super) fn send(
        &mut self,
        id: ProgramId,
        connection: Index,
        message: Message,
    ) -> CallResult {
        let mark = self.connection(id, connection)?;
        // The answer can bring an access. A message that gives an access leaves
        // a free place.
        match message.access {
            Some(index) => self.check_exists(id, index)?,
            None => self.check_free_place(id)?,
        }
        let port = self.port_of(mark).ok_or(CallError::OtherStopped)?;
        let receiver = self.resources.ports.get_mut(port);
        let receiver = receiver.and_then(|port| port.receiver.take());
        if let Some(receiver) = receiver {
            self.deliver(id, receiver, mark, message);
            self.wait(id, State::WaitsForAnswer, Some(receiver));
        } else {
            self.add_sender(port, id);
            self.wait(id, State::Sends(mark, message), None);
        }
        Ok(None)
    }

    pub(super) fn receive(
        &mut self,
        id: ProgramId,
        port: Index,
        answer: Option<(Index, Message)>,
    ) -> CallResult {
        let port_index = port;
        let port = self.port(id, port)?;
        // A message can bring an access and the access to answer it. The answer
        // of now leaves the places of its accesses.
        let mut free = 2_usize;
        if let Some((index, message)) = answer {
            if !matches!(self.resources.access(id, index), Access::Answer(_)) {
                return Err(CallError::NoAccess);
            }
            free = free.saturating_sub(1);
            if let Some(access) = message.access {
                self.check_exists(id, access)?;
                if access == index || access == port_index {
                    return Err(CallError::NoAccess);
                }
                free = free.saturating_sub(1);
            }
        }
        if !self.resources.has_free(id, free) {
            return Err(CallError::TableFull);
        }
        let sender = answer.and_then(|(index, message)| self.answer(id, index, message));

        if self.give_notice(id, port) || self.give_message(id, port) {
            if let Some(sender) = sender {
                self.make_ready(sender);
            }
            return Ok(None);
        }
        if let Some(port) = self.resources.ports.get_mut(port) {
            port.receiver = Some(id);
        }
        self.wait(id, State::Receives(port), sender);
        Ok(None)
    }

    pub(super) fn notify(
        &mut self,
        id: ProgramId,
        connection: Index,
        number: u64,
    ) -> Result<Output, CallError> {
        let mark = self.connection(id, connection)?;
        self.port_of(mark).ok_or(CallError::OtherStopped)?;
        self.notice(mark, number);
        Ok(Output::default())
    }

    pub(super) fn port_new(&mut self, id: ProgramId) -> Result<Output, CallError> {
        self.check_free_place(id)?;
        let program = self.resources.program(id).ok_or(CallError::NoAccess)?;
        if program.ports >= PORTS_OF_PROGRAM {
            return Err(CallError::NoMemory);
        }
        program.ports = program.ports.saturating_add(1);
        let port = Port {
            maker: Some(id),
            ..Port::default()
        };
        let Some(port) = self.resources.ports.add(port) else {
            self.uncount_port(Some(id));
            return Err(CallError::NoMemory);
        };
        Ok(self.give(id, Access::Port(port)).into())
    }

    pub(super) fn connection_new(
        &mut self,
        id: ProgramId,
        port: Index,
        number: u64,
    ) -> Result<Output, CallError> {
        let port = self.port(id, port)?;
        self.check_free_place(id)?;
        let mark = self.use_mark(id, port, number)?;
        Ok(self.give(id, Access::Connection(mark)).into())
    }

    pub(super) fn access_copy(
        &mut self,
        id: ProgramId,
        index: Index,
        rights: Rights,
    ) -> Result<Output, CallError> {
        let mut access = self.resources.access(id, index);
        if let Access::Memory(_, old) = &mut access {
            *old = old.and(rights);
            if !old.contain(Rights::READ) {
                return Err(CallError::BadArgument);
            }
        }
        self.check_free_place(id)?;
        match access {
            Access::Connection(mark) => self.add_user(mark),
            Access::Memory(block, _) => {
                if let Some(block) = self.resources.blocks.get_mut(block) {
                    block.users = block.users.saturating_add(1);
                }
            }
            Access::StartRight | Access::DeviceRight | Access::LogRight => {}
            // Each of these has one owner.
            Access::Empty | Access::Port(_) | Access::Answer(_) | Access::Program(_) => {
                return Err(CallError::NoAccess);
            }
        }
        Ok(self.give(id, access).into())
    }

    pub(super) fn access_drop(&mut self, id: ProgramId, index: Index) -> Result<Output, CallError> {
        self.check_exists(id, index)?;
        let access = self.resources.take(id, index);
        self.release(access);
        Ok(Output::default())
    }

    pub(super) fn timer(
        &mut self,
        id: ProgramId,
        port: Index,
        number: u64,
        time: u64,
    ) -> Result<Output, CallError> {
        let port = self.port(id, port)?;
        let mark = self.use_mark(id, port, number)?;
        if let Some(mark) = self.resources.marks.get_mut(mark) {
            mark.timer = time;
        }
        self.next_timer = self.next_timer.min(time);
        self.end_mark(mark);
        Ok(Output::default())
    }

    /// Sends the notice of each timer whose time is now or before.
    pub(super) fn send_timers(&mut self) {
        if self.next_timer > self.now {
            return;
        }
        let mut next = NEVER;
        for key in self.resources.marks.keys() {
            let Some(mark) = self.resources.marks.get_mut(key) else {
                continue;
            };
            if mark.timer > self.now {
                next = next.min(mark.timer);
            } else {
                mark.timer = NEVER;
                self.notice(key, 1);
            }
        }
        self.next_timer = next;
    }

    /// Ends the timers with a mark that this program made. It can have given
    /// their port to a program that runs on.
    pub(super) fn end_timers(&mut self, id: ProgramId) {
        for key in self.resources.marks.keys() {
            let mark = self.resources.marks.get_mut(key);
            if let Some(mark) = mark.filter(|mark| mark.maker == id && mark.timer != NEVER) {
                mark.timer = NEVER;
                self.remove_unused_mark(key);
            }
        }
    }

    /// Sends a notice. Without its port, the notice goes away.
    pub(super) fn notice(&mut self, key: Key<Mark>, number: u64) {
        let Some(mark) = self.resources.marks.get_mut(key) else {
            return;
        };
        let Some(port_key) = mark.port else {
            return;
        };
        if let Some(waiting) = &mut mark.notice {
            *waiting |= number;
            return;
        }
        mark.notice = Some(number);
        let Some(port) = self.resources.ports.get_mut(port_key) else {
            return;
        };
        let last = port.notices.last.replace(key);
        if last.is_none() {
            port.notices.first = Some(key);
        }
        let receiver = port.receiver.take();
        if let Some(last) = last.and_then(|last| self.resources.marks.get_mut(last)) {
            last.next_notice = Some(key);
        }
        if let Some(receiver) = receiver {
            self.give_notice(receiver, port_key);
            self.make_ready(receiver);
        }
    }

    /// Adds a user to the mark of a port with this number. Makes the mark when
    /// there is none.
    pub(super) fn use_mark(
        &mut self,
        id: ProgramId,
        port: Key<Port>,
        number: u64,
    ) -> Result<Key<Mark>, CallError> {
        let first = self.resources.ports.get(port).and_then(|port| port.marks);
        let mut next = first;
        while let Some(key) = next {
            let Some(mark) = self.resources.marks.get_mut(key) else {
                break;
            };
            if mark.number == number {
                mark.users = mark.users.saturating_add(1);
                return Ok(key);
            }
            next = mark.next;
        }
        let program = self.resources.program(id).ok_or(CallError::NoAccess)?;
        if program.marks >= MARKS_OF_PROGRAM {
            return Err(CallError::NoMemory);
        }
        let mark = Mark {
            users: 1,
            next: first,
            ..Mark::new(port, number, id)
        };
        let key = self.resources.marks.add(mark).ok_or(CallError::NoMemory)?;
        if let Some(program) = self.resources.program(id) {
            program.marks = program.marks.saturating_add(1);
        }
        if let Some(port) = self.resources.ports.get_mut(port) {
            port.marks = Some(key);
        }
        Ok(key)
    }

    /// Removes a user from a mark.
    pub(super) fn end_mark(&mut self, key: Key<Mark>) {
        if let Some(mark) = self.resources.marks.get_mut(key) {
            mark.users = mark.users.saturating_sub(1);
        }
        self.remove_unused_mark(key);
    }

    fn add_user(&mut self, key: Key<Mark>) {
        if let Some(mark) = self.resources.marks.get_mut(key) {
            mark.users = mark.users.saturating_add(1);
        }
    }

    fn remove_unused_mark(&mut self, key: Key<Mark>) {
        let Some(mark) = self.resources.marks.get(key) else {
            return;
        };
        if mark.users != 0 || mark.notice.is_some() || mark.timer != NEVER {
            return;
        }
        let Some(mark) = self.resources.marks.remove(key) else {
            return;
        };
        if let Some(maker) = self.resources.program(mark.maker) {
            maker.marks = maker.marks.saturating_sub(1);
        }
        let Some(port) = mark
            .port
            .and_then(|port| self.resources.ports.get_mut(port))
        else {
            return;
        };
        if port.marks == Some(key) {
            port.marks = mark.next;
            return;
        }
        let mut other = port.marks;
        while let Some(before) = other.and_then(|other| self.resources.marks.get_mut(other)) {
            if before.next == Some(key) {
                before.next = mark.next;
                return;
            }
            other = before.next;
        }
    }

    /// Releases an access that is not in a table any more.
    pub(super) fn release(&mut self, access: Access) {
        match access {
            Access::Port(port) => self.close_port(port),
            Access::Connection(mark) => self.end_mark(mark),
            Access::Answer(sender) => {
                if self.waits_for_answer(sender) {
                    self.set_result(sender, Err(CallError::OtherStopped));
                    self.make_ready(sender);
                }
            }
            Access::Memory(block, _) => self.release_block(block),
            Access::Program(program) => self.release_program(program),
            Access::Empty | Access::StartRight | Access::DeviceRight | Access::LogRight => {}
        }
    }

    fn close_port(&mut self, key: Key<Port>) {
        let Some(port) = self.resources.ports.remove(key) else {
            return;
        };
        self.uncount_port(port.maker);
        let mut sender = port.senders.first;
        while let Some(id) = sender {
            let program = self.resources.program(id);
            sender = program.and_then(|program| program.next.take());
            self.set_result(id, Err(CallError::OtherStopped));
            self.make_ready(id);
        }
        let mut next = port.marks;
        while let Some(key) = next {
            let Some(mark) = self.resources.marks.get_mut(key) else {
                return;
            };
            next = mark.next.take();
            mark.port = None;
            mark.notice = None;
            mark.next_notice = None;
            mark.timer = NEVER;
            for interrupt in &mut self.resources.interrupts {
                if *interrupt == Some(key) {
                    *interrupt = None;
                    mark.users = mark.users.saturating_sub(1);
                }
            }
            self.remove_unused_mark(key);
        }
    }

    fn uncount_port(&mut self, maker: Option<ProgramId>) {
        if let Some(maker) = maker.and_then(|maker| self.resources.program(maker)) {
            maker.ports = maker.ports.saturating_sub(1);
        }
    }

    /// Gives a message to a program that has two free places in its table.
    fn deliver(
        &mut self,
        sender: ProgramId,
        receiver: ProgramId,
        mark: Key<Mark>,
        message: Message,
    ) {
        // The access moves first. When it is the last connection of the mark,
        // the receiver has it then.
        let mark = self.resources.marks.get(mark).map_or(0, |mark| mark.number);
        let message = self.move_access(sender, receiver, message);
        let answer = self.resources.put(receiver, Access::Answer(sender));
        let output = Output {
            message,
            received: Some(Received { mark, answer }),
        };
        self.set_result(receiver, Ok(output));
    }

    /// Gives an answer, and returns the program that waited for it.
    fn answer(&mut self, id: ProgramId, index: Index, message: Message) -> Option<ProgramId> {
        let Access::Answer(sender) = self.resources.take(id, index) else {
            return None;
        };
        if self.waits_for_answer(sender) {
            let message = self.move_access(id, sender, message);
            self.set_result(sender, Ok(message.into()));
            return Some(sender);
        }
        if let Some(index) = message.access {
            let access = self.resources.take(id, index);
            self.release(access);
        }
        None
    }

    /// Moves the access of a message to the receiver, which has a free place.
    fn move_access(&mut self, from: ProgramId, to: ProgramId, message: Message) -> Message {
        let access = message.access.and_then(|index| {
            let access = self.resources.take(from, index);
            self.resources.put(to, access)
        });
        Message { access, ..message }
    }

    /// Gives the first notice of a port to a program. Returns `false` when there
    /// is none.
    fn give_notice(&mut self, receiver: ProgramId, port: Key<Port>) -> bool {
        let Some(port) = self.resources.ports.get_mut(port) else {
            return false;
        };
        let Some(key) = port.notices.first else {
            return false;
        };
        let Some(mark) = self.resources.marks.get_mut(key) else {
            return false;
        };
        port.notices.first = mark.next_notice.take();
        if port.notices.first.is_none() {
            port.notices.last = None;
        }
        let number = mark.notice.take().unwrap_or(0);
        let output = Output {
            message: Message::new([number, 0, 0, 0]),
            received: Some(Received {
                mark: mark.number,
                answer: None,
            }),
        };
        self.set_result(receiver, Ok(output));
        self.remove_unused_mark(key);
        true
    }

    /// Gives the message of the first sender in the queue to a program. Returns
    /// `false` when there is none.
    fn give_message(&mut self, receiver: ProgramId, port: Key<Port>) -> bool {
        let Some(port) = self.resources.ports.get_mut(port) else {
            return false;
        };
        let Some(sender) = port.senders.first else {
            return false;
        };
        let Some(Some(program)) = self.resources.programs.get_mut(sender.slot()) else {
            return false;
        };
        port.senders.first = program.next.take();
        if port.senders.first.is_none() {
            port.senders.last = None;
        }
        let State::Sends(mark, message) = program.state else {
            return false;
        };
        program.state = State::WaitsForAnswer;
        self.deliver(sender, receiver, mark, message);
        true
    }

    fn add_sender(&mut self, port: Key<Port>, sender: ProgramId) {
        let Some(port) = self.resources.ports.get_mut(port) else {
            return;
        };
        let last = port.senders.last.replace(sender);
        if last.is_none() {
            port.senders.first = Some(sender);
        }
        if let Some(last) = last.and_then(|last| self.resources.program(last)) {
            last.next = Some(sender);
        }
    }

    /// Removes a program that stops from the queue of a port.
    pub(super) fn remove_sender(&mut self, mark: Key<Mark>, sender: ProgramId) {
        let next = self
            .resources
            .program(sender)
            .and_then(|program| program.next.take());
        let Some(key) = self.port_of(mark) else {
            return;
        };
        let mut before = None;
        let mut other = self
            .resources
            .ports
            .get(key)
            .and_then(|port| port.senders.first);
        while let Some(id) = other.filter(|id| *id != sender) {
            before = Some(id);
            other = self.resources.program(id).and_then(|program| program.next);
        }
        if let Some(program) = before.and_then(|before| self.resources.program(before)) {
            program.next = next;
        }
        if let Some(port) = self.resources.ports.get_mut(key) {
            if before.is_none() {
                port.senders.first = next;
            }
            if next.is_none() {
                port.senders.last = before;
            }
        }
    }

    /// Stops the turn of a program, which waits now. The program in `other` is
    /// ready because of this.
    fn wait(&mut self, id: ProgramId, state: State, other: Option<ProgramId>) {
        let Some(program) = self.resources.program(id) else {
            return;
        };
        program.state = state;
        let level = program.level;
        let same_level = other
            .and_then(|other| self.resources.program(other))
            .filter(|other| other.level == level);
        if let Some(other) = same_level {
            other.state = State::Ready;
            let other = other.id;
            self.schedule.replace(level, id.slot(), other.slot());
        } else {
            self.schedule.remove(level, id.slot());
            if let Some(other) = other {
                self.make_ready(other);
            }
        }
    }

    /// Continues a program that waited.
    fn make_ready(&mut self, id: ProgramId) {
        if let Some(program) = self.resources.program(id) {
            program.state = State::Ready;
            let level = program.level;
            self.schedule.add(level, id.slot());
        }
    }

    fn waits_for_answer(&mut self, id: ProgramId) -> bool {
        let program = self.resources.program(id);
        program.is_some_and(|program| program.state == State::WaitsForAnswer)
    }

    pub(super) fn port(&self, id: ProgramId, index: Index) -> Result<Key<Port>, CallError> {
        match self.resources.access(id, index) {
            Access::Port(port) => Ok(port),
            _ => Err(CallError::NoAccess),
        }
    }

    fn connection(&self, id: ProgramId, index: Index) -> Result<Key<Mark>, CallError> {
        match self.resources.access(id, index) {
            Access::Connection(mark) => Ok(mark),
            _ => Err(CallError::NoAccess),
        }
    }

    fn port_of(&self, mark: Key<Mark>) -> Option<Key<Port>> {
        self.resources.marks.get(mark)?.port
    }

    fn check_exists(&self, id: ProgramId, index: Index) -> Result<(), CallError> {
        if self.resources.access(id, index) == Access::Empty {
            Err(CallError::NoAccess)
        } else {
            Ok(())
        }
    }
}
