// SPDX-License-Identifier: GPL-2.0-or-later
//! One slow phone search must leave the TV library worker available.
use super::*;
use crate::{library::Medium, logins::tests::Room};
use lumo_line::{cast::media::Kind, page::Page, player, wait};
use serde_json::{Value, json};

#[test]
fn slow_phone_search_leaves_tv_page_next_song_and_captions_ready() {
    const SECOND: Duration = Duration::from_secs(1);
    const DELAY: Duration = Duration::from_secs(5);
    const VISIT: &str = "1234567890abcdef1234567890abcdef";
    let mut sample = Sample::default();
    let album = sample.search("Low Water").unwrap().remove(0);
    let songs = sample.list(&album.id).unwrap();
    assert_eq!(songs[1].name, "Harbor Wall");
    let film = sample.search("Blue Hour").unwrap().remove(0);
    let title = sample.title(&film.id).unwrap();
    let track = title
        .tracks
        .iter()
        .find(|t| t.medium == Medium::Subtitles && !t.is_drawn)
        .unwrap()
        .number;
    let (began, started) = std::sync::mpsc::channel();
    sample.phone_search = Some(Arc::new(move || {
        began.send(Instant::now()).unwrap();
        std::thread::sleep(DELAY);
    }));

    let lab = Room::new("phone-delay");
    let mut server = Server::private(&lab.0).unwrap();
    let connect = || UnixStream::connect(server::socket(&lab.0)).unwrap();
    let mut tv = connect();
    let mut service = Service::new(
        Box::new(sample),
        lab.0.join("media"),
        server::user_of(&tv).unwrap(),
        lab.access(),
    )
    .unwrap();
    writeln!(tv, "{}", Remote::Visit(19, None).line()).unwrap();
    service.run(&mut server).unwrap();
    let owner = service.room.as_ref().unwrap().owner;

    // Use the real page socket to get an opaque source reference, then
    // wait for the phone reader itself to report that the delay began.
    let send = |body: Value| {
        let mut client = connect();
        client.set_read_timeout(Some(SECOND)).unwrap();
        let order = Order::Page(format!("library 19 0 {body}"));
        writeln!(client, "{}", order.line()).unwrap();
        BufReader::new(client)
    };
    let receive = |mut client: Client| {
        let mut page = String::new();
        client.read_line(&mut page).unwrap();
        let mut end = String::new();
        client.read_line(&mut end).unwrap();
        assert_eq!(end, "{\"done\":\"page\"}\n");
        serde_json::from_str::<Value>(&page).unwrap()
    };
    let root = send(
        json!({"VERSION":1,"VISIT":VISIT,"SEQ":1,"OP":"LIST","REF":"ROOT","LIMIT":20,"OFFSET":0}),
    );
    let until = Instant::now() + SECOND;
    loop {
        service.run(&mut server).unwrap();
        let files = [
            root.get_ref().as_fd(),
            service.worker.as_fd(),
            service.browsers.as_fd(),
        ];
        if wait(&files, until.saturating_duration_since(Instant::now())).unwrap()[0] {
            break;
        }
        assert!(Instant::now() < until);
    }
    let root = receive(root);
    let phone = send(
        json!({"VERSION":1,"VISIT":VISIT,"SEQ":2,"OP":"SEARCH","REF":root["ROWS"][0]["REF"],"QUERY":"Blue Hour","LIMIT":20,"OFFSET":0}),
    );
    service.run(&mut server).unwrap();
    let start = started.recv_timeout(SECOND).unwrap();

    // Take the TV's actual deliveries before the service sends them onward.
    // Each job must finish independently while the phone is still waiting.
    let mut dispatch = |job| {
        let from = Instant::now();
        assert!(service.worker.queue(owner, job).unwrap());
        let files = [service.worker.as_fd(), service.browsers.as_fd()];
        assert_eq!(wait(&files, SECOND).unwrap(), [true, false]);
        let delivery = service.worker.take().unwrap();
        assert_eq!(delivery.owner, owner);
        (delivery.answer, from.elapsed().as_micros())
    };
    let home = player::address(19, player::ROOT);
    let (page, page_us) = dispatch(Job::Page {
        selection: None,
        client: 2,
        order: Order::Page(home.clone()),
        watching: false,
        song: None,
        position: None,
        clients: 0,
        revision: 1,
    });
    let Answer::Page {
        reply: Ok(reply), ..
    } = page
    else {
        panic!()
    };
    assert!(!Page::read(&reply.lines, &home).unwrap().rows.is_empty());
    let (song, song_us) = dispatch(Job::Song {
        number: 2,
        id: songs[1].id.clone(),
        from: Duration::ZERO,
    });
    let Answer::Song(2, song) = song else {
        panic!()
    };
    let mut song = song.unwrap();
    song.follow(0);
    assert_eq!(song.message().unwrap().unwrap().kind, Kind::Frame);
    let (captions, captions_us) = dispatch(Job::Captions {
        id: film.id.clone(),
        track,
    });
    let Answer::Captions(id, n, Ok(captions)) = captions else {
        panic!()
    };
    assert_eq!((id, n), (film.id, track));
    assert!(!captions.at(SECOND).0.is_empty());
    assert!(start.elapsed() < DELAY);

    assert!(wait(&[service.browsers.as_fd()], DELAY + SECOND).unwrap()[0]);
    service.run(&mut server).unwrap();
    let result = receive(phone);
    assert_eq!(result["ROWS"][0]["NAME"], "Blue Hour");
    let elapsed = start.elapsed();
    assert!(elapsed >= DELAY);
    eprintln!(
        "phone search {} us, TV page {page_us} us, next song {song_us} us, captions {captions_us} us",
        elapsed.as_micros()
    );
}
