//! What a phone that was let in can ask for.

use super::*;

impl Hub {
    pub(super) fn order(&self, o: &Order, piece: &[u8]) -> (Value, Vec<u8>) {
        let plain = |v: Value| (v, Vec::new());
        match o.op.as_str() {
            "put" => plain(self.put(o)),
            "piece" => plain(self.piece(o, piece)),
            "end" => plain(self.end(o)),
            "stop" => {
                let mut s = self.state();
                s.stopped.insert(o.id.clone());
                let known = s.incoming.remove(&o.id).is_some() || s.offers.iter().any(|f| f.id == o.id);
                drop(s);
                if known {
                    (self.ear)(Event::Failed(o.id.clone(), Fail::Stopped));
                }
                plain(json!({}))
            }
            "text" if !o.text.trim().is_empty() && o.text.len() <= TEXT => {
                (self.ear)(Event::Text(o.text.clone()));
                plain(json!({}))
            }
            "get" => self.get(o),
            _ => plain(json!({"error": "unknown"})),
        }
    }

    fn put(&self, o: &Order) -> Value {
        let folder = self.folder.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let mut s = self.state();
        if s.incoming.len() >= AT_ONCE {
            return json!({"error": "busy"});
        }
        let id = id();
        match Incoming::new(&folder, &o.name, o.size, &id) {
            Ok(i) => {
                let name = i.name.clone();
                s.incoming.insert(id.clone(), i);
                drop(s);
                (self.ear)(Event::Moving { id: id.clone(), name, out: false, done: 0, size: o.size });
                json!({"id": id})
            }
            Err(e) => {
                drop(s);
                let (word, why) = said(e);
                let name = crate::inbox::clean(&o.name);
                (self.ear)(Event::Moving { id: id.clone(), name, out: false, done: 0, size: o.size });
                (self.ear)(Event::Failed(id, why));
                json!({"error": word})
            }
        }
    }

    fn piece(&self, o: &Order, piece: &[u8]) -> Value {
        // It is taken out while it is written, so that the others do not wait for the disk.
        let (taken, round) = {
            let mut s = self.state();
            (s.incoming.remove(&o.id), s.round)
        };
        let Some(mut i) = taken else { return json!({"error": "gone"}) };
        if o.at != i.at {
            // The answer to the last piece got lost; the phone goes on from here.
            let at = i.at;
            self.state().incoming.insert(o.id.clone(), i);
            return json!({"at": at});
        }
        match i.add(o.at, piece) {
            Ok(()) => {
                let (at, name, size) = (i.at, i.name.clone(), i.size);
                let mut s = self.state();
                // It may have been stopped, or the phone may have gone, while the disk was busy.
                if s.closed || s.round != round || s.stopped.contains(&o.id) {
                    return json!({"error": "gone"});
                }
                s.incoming.insert(o.id.clone(), i);
                drop(s);
                (self.ear)(Event::Moving { id: o.id.clone(), name, out: false, done: at, size });
                json!({"at": at})
            }
            Err(e) => {
                let (word, why) = said(e);
                (self.ear)(Event::Failed(o.id.clone(), why));
                json!({"error": word})
            }
        }
    }

    fn end(&self, o: &Order) -> Value {
        let Some(i) = self.state().incoming.remove(&o.id) else { return json!({"error": "gone"}) };
        match i.finish() {
            Ok(name) => {
                let shown = name.to_string_lossy().into_owned();
                (self.ear)(Event::Arrived(o.id.clone(), Some(name)));
                json!({"name": shown})
            }
            Err(e) => {
                let (word, why) = said(e);
                (self.ear)(Event::Failed(o.id.clone(), why));
                json!({"error": word})
            }
        }
    }

    fn get(&self, o: &Order) -> (Value, Vec<u8>) {
        let gone = || (json!({"error": "gone"}), Vec::new());
        let mut s = self.state();
        let Some(offer) = s.offers.iter_mut().find(|f| f.id == o.id) else { return gone() };
        let Some(left) = offer.size.checked_sub(o.at) else { return gone() };
        let mut piece = vec![0; left.min(PIECE as u64) as usize];
        let same = found(&offer.file).is_ok_and(|f| f.identity.size == offer.size);
        if !same || offer.file.read_exact_at(&mut piece, o.at).is_err() {
            let id = o.id.clone();
            s.offers.retain(|f| f.id != id);
            self.changed(s);
            (self.ear)(Event::Failed(id, Fail::Changed));
            return gone();
        }
        // Everything up to here has arrived, or the phone would not ask for what comes after it.
        offer.done = offer.done.max(o.at);
        let last = o.at + piece.len() as u64 == offer.size;
        let (name, size, done) = (offer.name.clone(), offer.size, o.at + piece.len() as u64);
        drop(s);
        (self.ear)(Event::Moving { id: o.id.clone(), name, out: true, done, size });
        if last {
            (self.ear)(Event::Arrived(o.id.clone(), None));
        }
        (json!({"at": o.at, "size": size}), piece)
    }
}

fn said(e: Errno) -> (&'static str, Fail) {
    match e {
        Errno::NOSPC | Errno::DQUOT | Errno::FBIG => ("full", Fail::Full),
        _ => {
            eprintln!("hale-send: a file did not arrive: {e}");
            ("refused", Fail::Refused)
        }
    }
}
