//! Added by Aegis (D-032): what our changes to this library must keep doing.

use super::*;

fn message_naming(process: u32, handle: isize) -> Vec<u8> {
    let mut oob = OutOfBandMessage::new(process);
    oob.channel_handles.push(handle);
    message_with(oob)
}

fn message_with(oob: OutOfBandMessage) -> Vec<u8> {
    let oob = postcard::to_allocvec(&oob).unwrap();
    let mut message = 0u32.to_ne_bytes().to_vec();
    message.extend((oob.len() as u32).to_ne_bytes());
    message.extend(oob);
    message
}

/// A page that names a handle of the browser, or another program, loses its channel.
#[test]
fn handles_a_page_does_not_have_are_refused() {
    let (own, _receiver) = channel().unwrap();
    let handle = own.handle.as_raw().0 as isize;
    let mut other = std::process::Command::new("cmd.exe")
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    for process in [*CURRENT_PROCESS_ID, other.id()] {
        let (sender, receiver) = channel().unwrap();
        write_buf(&sender.handle, &message_naming(process, handle)).unwrap();
        assert!(matches!(receiver.recv(), Err(WinIpcError::ChannelClosed)));
    }
    other.kill().unwrap();
    other.wait().unwrap();
    // The handle that was named still works.
    own.send(b"still here", vec![], vec![]).unwrap();
}

/// Each handle sent within this process is accepted once.
#[test]
fn sent_handles_arrive_once() {
    let (sender, receiver) = channel().unwrap();
    let (inner, inner_receiver) = channel().unwrap();
    sender.send(b"", vec![OsIpcChannel::Sender(inner)], vec![]).unwrap();
    let mut message = receiver.recv().unwrap();
    let inner = message.os_ipc_channels[0].to_sender();
    inner.send(b"hello", vec![], vec![]).unwrap();
    assert_eq!(inner_receiver.recv().unwrap().data, b"hello");
    let handle = inner.handle.as_raw().0 as isize;
    write_buf(&sender.handle, &message_naming(*CURRENT_PROCESS_ID, handle)).unwrap();
    assert!(receiver.recv().is_err());
}

/// Otherwise reading it would run past its end and crash the browser.
#[test]
fn shared_memory_is_not_longer_than_it_is() {
    let memory = OsIpcSharedMemory::from_bytes(&[7; 100]);
    let handle = || dup_handle(&memory.handle).unwrap();
    assert_eq!(OsIpcSharedMemory::from_handle(handle(), 100).unwrap()[99], 7);
    assert!(OsIpcSharedMemory::from_handle(handle(), 1 << 20).is_err());
}

/// Closing a set used to crash when one of its channels had just ended.
#[test]
fn a_set_closes_while_a_channel_ends() {
    let mut set = OsIpcReceiverSet::new().unwrap();
    let (ended, first) = channel().unwrap();
    let (_open, second) = channel().unwrap();
    set.add(first).unwrap();
    set.add(second).unwrap();
    drop(ended);
    drop(set);
}

/// The pipe an AppContainer uses instead of a named one.
#[test]
fn unnamed_pipes_carry_messages() {
    let (reader, writer) = sandbox::unnamed_pipe().unwrap();
    let (sender, receiver) = (OsIpcSender::from_handle(writer), OsIpcReceiver::from_handle(reader));
    let big = vec![3; 200_000];
    let reading = thread::spawn(move || {
        let first = receiver.recv().unwrap().data;
        let second = receiver.recv().unwrap().data;
        (first, second, receiver.recv().is_err())
    });
    sender.send(b"small", vec![], vec![]).unwrap();
    sender.send(&big, vec![], vec![]).unwrap();
    drop(sender);
    assert_eq!(reading.join().unwrap(), (b"small".to_vec(), big, true));
}

/// Nobody reads yet, and still the sender goes on (D-093). The thread of a page stood still for half
/// of the time while a film played.
#[test]
fn large_messages_do_not_wait_for_their_reader() {
    let (sender, receiver) = channel().unwrap();
    let big: Vec<u8> = (0..5_000_000).map(|number| number as u8).collect();
    sender.send(&big, vec![], vec![]).unwrap();
    sender.send(b"small", vec![], vec![]).unwrap();
    assert!(receiver.recv().unwrap().data == big);
    assert_eq!(receiver.recv().unwrap().data, b"small");
}

/// A page that says that its large message is longer than the memory it gives loses its channel.
#[test]
fn a_large_message_is_not_longer_than_its_memory() {
    for (size, is_right) in [(100, true), (1 << 20, false), (u64::MAX, false)] {
        let (sender, receiver) = channel().unwrap();
        let memory = OsIpcSharedMemory::from_bytes(&[7; 100]);
        let handle = dup_handle(&memory.handle).unwrap().take_raw().0 as isize;
        let mut oob = OutOfBandMessage::new(*CURRENT_PROCESS_ID);
        oob.big_data_handle = Some((handle, size));
        sandbox::sent_to_self(handle);
        write_buf(&sender.handle, &message_with(oob)).unwrap();
        match receiver.recv() {
            Ok(message) => assert!(is_right && message.data == [7; 100]),
            Err(error) => assert!(!is_right && matches!(error, WinIpcError::ChannelClosed)),
        }
    }
}
