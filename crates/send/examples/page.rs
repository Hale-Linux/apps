//! Serves the page on this computer only, for a look at it: `page FOLDER [FILE…]`. Every phone is let in
//! after two seconds.

use hale_apps_common::files::Root;
use hale_send::{
    hub::{Event, Hub},
    server::{Address, Server},
};
use std::{net::Ipv4Addr, path::Path, sync::Arc, sync::mpsc::channel, thread, time::Duration};

fn main() -> std::io::Result<()> {
    let mut all = std::env::args().skip(1);
    let folder = all.next().expect("a folder for what arrives");
    let (say, ears) = channel();
    let folder = Arc::new(Root::open(Path::new(&folder))?);
    let hub = Arc::new(Hub::new(folder, Arc::new(move |e| drop(say.send(e))))?);
    let server = Server::start(hub.clone(), Address { ip: Ipv4Addr::LOCALHOST, prefix: 8 }, 0)?;
    println!("{}", server.address());
    for file in all {
        hub.offer(Path::new(&file))?;
    }
    hub.say("https://halelinux.org");
    for event in ears {
        eprintln!("{event:?}");
        if matches!(event, Event::Knock { .. }) {
            thread::sleep(Duration::from_secs(2));
            hub.decide(true);
        }
    }
    Ok(())
}
