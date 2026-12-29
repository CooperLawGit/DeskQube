use super::index::*;
use std::time::Instant;

#[test]
fn long_queries_keep_scope_and_ranking_across_pages() {
    let mut ix = Index::new(r"E:\");
    let a = ix.insert(0, "Only", true);
    let b = ix.insert(0, "Other", true);
    let prefix = "CommonAsset_Texture_Sprite_Prefab_Configuration_Hero_";
    for i in 0..5000 {
        ix.insert(a, &format!("{prefix}{i:05}.png"), false);
    }
    let name = format!("{prefix}英雄Test.Png");
    let id = ix.insert(a, &name, false);
    ix.insert(b, &name, false);
    let path = ix.path(id);
    for suffix in ["英雄test", "YXTEST", "yingxiongtest"] {
        assert_eq!(
            lookup(&ix, &format!(r"Only\{prefix}{suffix}")),
            [path.as_str()]
        );
    }
    assert_eq!(ix.child(a, &name), Some(id));
    let stop = std::cell::Cell::new(0);
    let result = ix.search(&format!("{prefix}absent"), || {
        stop.set(stop.get() + 1);
        stop.get() > 1
    });
    assert!(result.is_none() && stop.get() > 1);
}

#[test]
#[ignore = "long asset names with a shared prefix"]
fn long_name_benchmark() {
    let mut ix = Index::new(r"E:\");
    let mut name = String::new();
    for i in 0..300_000 {
        name = format!("Sprites_UnityProject_Panels_Character_Default_Thumbnail_{i:06}.png");
        ix.insert(0, &name, false);
    }
    ix.trim();
    let mut times = Vec::new();
    for _ in 0..31 {
        let start = Instant::now();
        assert_eq!(lookup(&ix, &name), [ix.path(300_000)]);
        times.push(start.elapsed());
    }
    times.sort();
    println!("long asset p50 {:?} p95 {:?}", times[15], times[29]);
}

#[test]
fn empty_and_legacy_caches_load_and_rebuild_safely() {
    let path = std::env::current_exe()
        .unwrap()
        .with_extension("empty-test.idx");
    assert!(!path.exists());
    let mut ix = Index::new(r"D:\Cache");
    ix.save(&path, || false).unwrap();
    let mut restored = Index::load(&path, &ix.root, 1 << 20, || false).unwrap();
    assert_eq!(restored.len(), 0);
    restored.insert(0, "测试.txt", false);
    assert_eq!(lookup(&restored, "cs"), [r"D:\Cache\测试.txt"]);
    drop(restored);
    ix.insert(0, "Legacy英雄.lua", false);
    ix.write_snapshot(std::fs::File::create(&path).unwrap(), || false)
        .unwrap();
    let legacy = Index::load(&path, &ix.root, 1 << 20, || false).unwrap();
    assert_eq!(lookup(&legacy, "legacyyx"), [r"D:\Cache\Legacy英雄.lua"]);
    legacy.save(&path, || false).unwrap();
    let next = Index::load(&path, &ix.root, 1 << 20, || false).unwrap();
    assert_eq!(
        lookup(&next, "legacyyingxiong"),
        [r"D:\Cache\Legacy英雄.lua"]
    );
    drop(next);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn mapped_cache_survives_appends_deletions_and_replacement() {
    let path = std::env::current_exe()
        .unwrap()
        .with_extension("mapped-test.idx");
    assert!(!path.exists());
    let mut ix = Index::new(r"D:\Docs");
    let folder = ix.insert(0, "测试", true);
    ix.insert(folder, "Hero英雄.Lua", false);
    let gone = ix.insert(0, "secret-removed.txt", false);
    ix.remove(gone);
    ix.save(&path, || false).unwrap();
    let open = |root| Index::load(&path, root, 8 << 20, || false);
    assert!(open(r"D:\other").is_err());
    assert!(Index::load(&path, &ix.root, 64, || false).is_err());
    assert!(Index::load(&path, &ix.root, 8 << 20, || true).is_err());
    let mut restored = open(&ix.root).unwrap();
    assert_eq!(lookup(&restored, "heroyx"), [r"D:\Docs\测试\Hero英雄.Lua"]);
    assert_eq!(restored.len(), 2);
    assert!(!std::fs::read(&path)
        .unwrap()
        .windows(14)
        .any(|w| w == b"secret-removed"));
    for i in 0..4096 {
        restored.insert(folder, &format!("配置Item{i}.Txt"), false);
    }
    restored.save(&path, || false).unwrap();
    let next = open(&ix.root).unwrap();
    assert_eq!(
        lookup(&next, r"D:\Docs\测试\pzitem4095"),
        [r"D:\Docs\测试\配置Item4095.Txt"]
    );
    assert_eq!(lookup(&restored, "heroyingxiong").len(), 1);
    drop(next);
    drop(restored);
    let mut buf = std::fs::read(&path).unwrap();
    let last = buf.len() - 1;
    for at in [0, 16, buf.len() / 2, last] {
        buf[at] ^= 1;
        std::fs::write(&path, &buf).unwrap();
        assert!(open(&ix.root).is_err());
        buf[at] ^= 1;
    }
    std::fs::write(&path, &buf[..last]).unwrap();
    assert!(open(&ix.root).is_err());
    std::fs::remove_file(path).unwrap();
}

#[test]
fn snapshot_roundtrip_and_damage() {
    let mut ix = Index::new(r"C:\项目");
    let parent = ix.insert(0, "Ui", true);
    ix.insert(parent, "Hero英雄.Lua", false);
    let removed = ix.insert(0, "移除", true);
    ix.remove(removed);
    ix.insert(0, "配置", false);
    let mut bytes = Vec::new();
    ix.write_snapshot(&mut bytes, || false).unwrap();
    let read = |data: &[u8], root: &str| Index::read_snapshot(data, root, 1 << 20, || false);
    let restored = read(&bytes, &ix.root).unwrap();
    assert_eq!(restored.len(), 3);
    assert_eq!(lookup(&restored, "heroyx"), [r"C:\项目\Ui\Hero英雄.Lua"]);
    assert_eq!(lookup(&restored, "配置"), [r"C:\项目\配置"]);
    assert!(read(&bytes, r"C:\项目2").is_err());
    assert!(Index::read_snapshot(&bytes[..], &ix.root, 4, || false).is_err());
    assert!(Index::read_snapshot(&bytes[..], &ix.root, 1 << 20, || true).is_err());
    for i in 0..bytes.len() {
        assert!(read(&bytes[..i], &ix.root).is_err());
        let mut bad = bytes.clone();
        bad[i] ^= 0x01;
        assert!(read(&bad, &ix.root).is_err(), "corrupt byte {i}");
    }
    for name in [".", "..", "a/b", r"a\b", "a:b", "a\0b"] {
        let mut bad = Index::new(&ix.root);
        bad.insert(0, name, true);
        let mut invalid = Vec::new();
        bad.write_snapshot(&mut invalid, || false).unwrap();
        assert!(read(&invalid, &ix.root).is_err(), "{name:?}");
    }
}

#[test]
fn non_contiguous_children_and_filters() {
    let mut ix = Index::new(r"D:\");
    let dir = ix.insert(0, "工作", true);
    let other = ix.insert(0, "测试", true);
    for i in 0..9000 {
        let parent = if i < 4350 { dir } else { other };
        ix.insert(parent, &format!("素材AlpHa{i:05}.png"), false);
    }
    let sub = ix.insert(dir, "新增", true);
    ix.insert(sub, "英雄配置表.txt", false);
    ix.insert(0, "小项目", true);
    assert_eq!(ix.child(dir, "新增"), Some(sub));
    for i in [
        0, 1, 30, 31, 32, 63, 64, 65, 127, 128, 4094, 4095, 4096, 4347, 4348, 4349, 4350, 8999,
    ] {
        let term = format!("alpha{i:05}");
        let path = format!(
            r"D:\{}\素材AlpHa{i:05}.png",
            if i < 4350 { "工作" } else { "测试" }
        );
        assert_eq!(lookup(&ix, &term), [path.as_str()]);
        assert_eq!(lookup(&ix, &format!("{}.png", term)), [path]);
    }
    assert_eq!(
        lookup(&ix, r"工作\新增\yxpzb"),
        [r"D:\工作\新增\英雄配置表.txt"]
    );
    assert_eq!(lookup(&ix, r"工作\英雄"), [r"D:\工作\新增\英雄配置表.txt"]);
    ix.remove(dir);
    assert!(ix.child(0, "工作").is_none());
    assert!(lookup(&ix, "yxpzb").is_empty());
    assert_eq!(ix.len(), 4652);
    assert_eq!(lookup(&ix, r"测试\素材").len(), LIMIT);
}

#[test]
fn compact_directory_entries() {
    let mut ix = Index::new(r"C:\");
    for i in 0..1024 {
        let d = ix.insert(0, &format!("Dir{i}"), true);
        for j in 0..100 {
            ix.insert(d, &format!("item{j}"), false);
        }
    }
    ix.trim();
    assert!(
        ix.bytes() < ix.len() * 20,
        "{} B/entry",
        ix.bytes() / ix.len()
    );
    assert_eq!(lookup(&ix, r"Dir13\item15"), [r"C:\Dir13\item15"]);
}

#[test]
fn reconcile_case_sensitive_siblings() {
    let mut ix = Index::new(r"D:\");
    let first = ix.insert(0, "英雄.LUA", false);
    let second = ix.insert(0, "英雄.lua", false);
    let mut previous = ix.directory(0);
    assert_eq!(ix.take_cached(&mut previous, "英雄.lua"), Some(second));
    assert_eq!(ix.take_cached(&mut previous, "英雄.lua"), None);
    ix.remove_missing(previous);
    assert!(!ix.active(first));
    assert_eq!(lookup(&ix, "英雄"), [r"D:\英雄.lua"]);
}

#[test]
fn cached_directory_handles_reordering_after_matching_prefix() {
    let mut ix = Index::new(r"D:\");
    let ids = ["B.txt", "a.txt", "c.txt", "A.txt", "d.txt"].map(|name| ix.insert(0, name, false));
    let mut previous = ix.directory(0);
    for i in [0, 3, 1, 2] {
        let path = ix.path(ids[i]);
        let name = &path[ix.root.len()..];
        assert_eq!(ix.take_cached(&mut previous, name), Some(ids[i]));
        assert_eq!(ix.take_cached(&mut previous, name), None);
    }
    ix.remove_missing(previous);
    assert_eq!(ix.len(), 4);
    assert!(!ix.active(ids[4]));
}

#[test]
#[ignore = "validate cached entries in a large directory"]
fn cache_lookup_benchmark() {
    let mut ix = Index::new(r"D:\");
    let mut entries = (0..50_000)
        .map(|i| {
            let name = format!("Ui_英雄_{i:05}.lua");
            (ix.insert(0, &name, false), name)
        })
        .collect::<Vec<_>>();
    ix.trim();
    for order in ["original", "reversed"] {
        let mut times = Vec::new();
        for _ in 0..11 {
            let start = Instant::now();
            let mut previous = ix.directory(0);
            for (id, name) in &entries {
                assert_eq!(ix.take_cached(&mut previous, name), Some(*id));
            }
            ix.remove_missing(previous);
            times.push(start.elapsed());
            assert_eq!(ix.len(), entries.len());
        }
        times.sort();
        println!(
            "50k cached entries ({order}) p50 {:?} p95 {:?}",
            times[5], times[10]
        );
        entries.reverse();
    }
}

#[test]
fn filter_crosses_byte_and_page_edges() {
    for edge in [1024, 65536, 131072] {
        for delta in 0..=24 {
            let mut ix = Index::new(r"E:\");
            let pad = edge - delta - 1;
            for _ in 0..pad / 200 {
                ix.insert(0, &"a".repeat(199), false);
            }
            if pad % 200 != 0 {
                ix.insert(0, &"a".repeat(pad % 200 - 1), false);
            }
            ix.insert(0, "素材英雄1234.png", false);
            for q in [
                "素材英雄1234.png",
                "材英雄1234",
                "ext:png",
                "英雄",
                "scyx",
                "pn",
                "34",
            ] {
                assert_eq!(
                    lookup(&ix, q),
                    [r"E:\素材英雄1234.png"],
                    "edge={edge} delta={delta} query={q}"
                );
            }
        }
    }
}

#[test]
fn alias_filter_crosses_blocks_and_tracks_live_changes() {
    let mut ix = Index::new(r"D:\");
    let dir = ix.insert(0, "Docs", true);
    // Each 英 contributes seven bytes including the two terminators.
    for edge in [1024, 65536, 131072] {
        let mut test = Index::new(&ix.root);
        let mut size = 1;
        while size + 7 < edge {
            test.insert(0, "英", false);
            size += 7;
        }
        test.trim();
        let file = test.insert(0, "Ui英雄配置表_12345678901234567890.XLSX", false);
        for q in [
            "uiyxpzb_123456789",
            "uiyingxiongpeizhibiao_12345678901234567890.xlsx",
            "xiongpei ext:xlsx",
            "yx",
            "iy",
            "gp",
            "ui",
            "45",
        ] {
            assert_eq!(lookup(&test, q), [test.path(file)], "{edge} {q}");
        }
        test.remove(file);
        assert!(lookup(&test, "uiyx").is_empty());
    }
    for i in 0..LIMIT + 1 {
        ix.insert(dir, &format!("英雄配置_{i}.txt"), false);
    }
    ix.trim();
    ix.insert(0, "英雄配置", false);
    let exact = ix.insert(dir, "英雄配置", false);
    for q in [r"Docs\yxpz", r"Docs\yingxiongpeizhi"] {
        let paths = lookup(&ix, q);
        assert_eq!(paths.len(), LIMIT);
        assert_eq!(paths[0], ix.path(exact));
        assert!(paths.iter().all(|p| p.starts_with(r"D:\Docs\")));
    }
    ix.remove(dir);
    assert_eq!(lookup(&ix, "yxpz"), [r"D:\英雄配置"]);
}

#[test]
fn mixed_names_match_exhaustive_search() {
    let mut ix = Index::new(r"D:\");
    let mut seed = 7u32;
    let mut names = Vec::new();
    for i in 0..20_000 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let prefix = [
            "卡牌",
            "活动数据",
            "UI模型",
            "角色属性",
            "场景图",
            "网络",
            "脚本",
            "用户配置",
        ][(seed >> 29) as usize];
        let name = format!("{prefix}_{seed:X}-{i}.lua");
        ix.insert(0, &name, false);
        names.push(name);
    }
    for name in names.iter().step_by(193) {
        let q = name.split_once('_').unwrap().1[..4].to_ascii_lowercase();
        let mut expected = names
            .iter()
            .filter(|n| n.to_ascii_lowercase().contains(&q))
            .map(|n| format!(r"D:\{n}"))
            .collect::<Vec<_>>();
        let mut actual = lookup(&ix, &q);
        expected.sort();
        actual.sort();
        assert_eq!(expected, actual);
    }
}

#[test]
fn match_ranges_in_utf16() {
    use super::index::highlights;
    assert_eq!(
        highlights("😀英雄Hero.lua", r"游戏\英雄 HERO ext:lua"),
        [2..4, 4..8, 8..12]
    );
    assert_eq!(highlights("英雄配置表.xlsx", "yx pz"), [0..2, 2..4]);
    let phonetic = highlights("😀英雄配置表.xlsx", "xiongpei");
    assert_eq!(phonetic.len(), 1);
    assert_eq!(phonetic[0], 3..5);
    assert_eq!(highlights("FooFoo.txt", "foo *.TXT"), [0..3, 3..6, 6..10]);
    assert!(highlights("文件", r"资料\").is_empty());
    assert!(highlights("文件", "abc").is_empty());
}

#[test]
fn animation_finishes_and_can_be_interrupted() {
    use super::view::Motion;
    let start = Instant::now();
    let m = Motion {
        start,
        from_y: 200,
        to_y: 188,
        from_h: 110,
        to_h: 490,
    };
    assert_eq!(m.at(start), (200, 110, false));
    let (y, h, done) = m.at(start + std::time::Duration::from_millis(45));
    assert!((188..200).contains(&y) && (110..490).contains(&h) && !done);
    let next = Motion {
        from_y: y,
        from_h: h,
        to_h: 162,
        ..m
    };
    assert_eq!(next.at(start), (y, h, false));
    assert_eq!(
        next.at(start + std::time::Duration::from_millis(150)),
        (188, 162, true)
    );
}

#[test]
fn transition_timer_stops_when_dragging_or_hiding() {
    use super::view::{Motion, TRANSITION};
    use crate::*;
    unsafe {
        let root = std::env::current_dir().unwrap().join("src");
        let search = super::Search::new(null_mut(), root.to_str().unwrap(), false).unwrap();
        let h = search.h;
        let Area(_, y, _, height) = rect(h);
        let start = || {
            assert_ne!(SetTimer(h, TRANSITION, 15, None), 0);
            search.state.motion.set(Some(Motion {
                start: Instant::now(),
                from_y: y,
                to_y: y + 5,
                from_h: height,
                to_h: height + 40,
            }));
        };
        start();
        SendMessageW(h, WM_ENTERSIZEMOVE, 0, 0);
        assert!(search.state.motion.get().is_none());
        assert_eq!(KillTimer(h, TRANSITION), 0);
        let Area(_, top, _, new_height) = rect(h);
        assert_eq!((top, new_height), (y + 5, height + 40));
        start();
        search.state.hide(h);
        assert!(search.state.motion.get().is_none());
        assert_eq!(KillTimer(h, TRANSITION), 0);
    }
}

#[test]
fn recent_queries() {
    use crate::*;
    unsafe {
        let root = std::env::current_dir().unwrap().join("src");
        let search = super::Search::new(null_mut(), root.to_str().unwrap(), false).unwrap();
        let h = search.h;
        let height = || {
            let mut rc = zeroed();
            GetClientRect(h, &mut rc);
            rc.bottom
        };
        let idle = height();
        let visible = |id| GetWindowLongW(GetDlgItem(h, id), GWL_STYLE) as u32 & WS_VISIBLE != 0;
        assert!(!visible(20));
        for q in [
            "旧词",
            "文档",
            "素材",
            "ABC",
            "配置",
            "英雄😀",
            "  abc  ",
            "表格",
            "  ",
        ] {
            SetDlgItemTextW(h, 10, wide(q).as_ptr());
            search.state.hide(h);
        }
        assert!(visible(20) && visible(25) && visible(26));
        assert!(height() > idle);
        let text = |id| {
            let mut buf = [0; 512];
            let n = GetDlgItemTextW(h, id, buf.as_mut_ptr(), 512);
            String::from_utf16_lossy(&buf[..n as usize])
        };
        assert_eq!(
            (20..26).map(text).collect::<Vec<_>>(),
            ["表格", "abc", "英雄😀", "配置", "素材", "文档"]
        );
        SendDlgItemMessageW(h, 22, BM_CLICK, 0, 0);
        assert_eq!(text(10), "英雄😀");
        assert!(!visible(20) && !visible(26));
        assert!(search.state.pending.get());
        search.state.hide(h);
        assert_eq!(text(20), "英雄😀");
        SetDlgItemTextW(h, 10, w!("未上屏"));
        search.state.composing.set(true);
        search.state.hide(h);
        assert_eq!(text(20), "英雄😀");
        SendDlgItemMessageW(h, 26, BM_CLICK, 0, 0);
        assert!(!visible(20) && !visible(26));
        assert!((20..26).all(|i| text(i).is_empty()));
        assert_eq!(height(), idle);
    }
}

#[test]
fn native_result_list() {
    use crate::*;
    assert!(super::roots("invalid-relative-root").is_err());
    let root = std::env::current_dir().unwrap().join("src");
    unsafe {
        let search = super::Search::new(null_mut(), root.to_str().unwrap(), false).unwrap();
        let h = search.h;
        let height = || {
            let mut rc = zeroed();
            GetClientRect(h, &mut rc);
            rc.bottom
        };
        assert_eq!(GetWindowLongW(h, GWL_STYLE) as u32 & WS_CAPTION, 0);
        SendMessageW(h, WM_SETTINGCHANGE, 0, 0);
        search.state.place(h);
        let idle = height();
        assert!(idle > 0);
        SetDlgItemTextW(h, 10, w!("ext:rs"));
        search.state.request(h);
        let now = Instant::now();
        loop {
            search.state.refresh(h);
            if SendDlgItemMessageW(h, 11, LB_GETCOUNT, 0, 0) > 7 {
                break;
            }
            assert!(now.elapsed().as_secs() < 5);
            std::thread::sleep(Duration::from_millis(10));
        }
        let row = SendDlgItemMessageW(h, 11, LB_GETITEMHEIGHT, 0, 0) as i32;
        assert!(row >= 48);
        assert!(height() > idle + 6 * row && height() < idle + 8 * row);
        assert_eq!(super::selected(h), 0);
        let mut msg: MSG = zeroed();
        msg.hwnd = GetDlgItem(h, 10);
        msg.message = WM_KEYDOWN;
        SendMessageW(msg.hwnd, WM_IME_STARTCOMPOSITION, 0, 0);
        for key in [VK_UP, VK_DOWN, VK_ESCAPE, VK_RETURN] {
            msg.wParam = key as usize;
            assert!(!super::translate(h, &msg));
        }
        SendMessageW(msg.hwnd, WM_IME_ENDCOMPOSITION, 0, 0);
        msg.wParam = VK_DOWN as usize;
        assert!(super::translate(h, &msg));
        assert_eq!(super::selected(h), 1);
        for _ in 0..7 {
            assert!(super::translate(h, &msg));
        }
        assert_eq!(super::selected(h), 8);
        assert!(SendDlgItemMessageW(h, 11, LB_GETTOPINDEX, 0, 0) > 0);
        SetDlgItemTextW(h, 10, w!("definitely-absent-deskqube-123"));
        search.state.request(h);
        while search.state.engine.shared.reports.lock().unwrap()[0].generation
            != search.state.generation.get()
        {
            assert!(now.elapsed().as_secs() < 5);
            std::thread::sleep(Duration::from_millis(5));
        }
        search.state.refresh(h);
        assert_eq!(super::selected(h), -1);
        assert!(height() > idle && height() < idle + 2 * row);
        SetDlgItemTextW(h, 10, w!(""));
        search.state.request(h);
        assert_eq!(height(), idle);
        msg.wParam = VK_ESCAPE as usize;
        assert!(super::translate(h, &msg));
        assert_eq!(SendDlgItemMessageW(h, 11, LB_GETCOUNT, 0, 0), 0);
        drop(search);
        assert_eq!(IsWindow(h), 0);
    }
}

#[test]
#[ignore = "measure Win32 result updates in isolation"]
fn launcher_redraws() {
    use crate::*;
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetGuiResources, GR_GDIOBJECTS,
    };
    unsafe {
        let root = std::env::current_dir().unwrap().join("src");
        let search = super::Search::new(null_mut(), root.to_str().unwrap(), false).unwrap();
        let h = search.h;
        SetDlgItemTextW(h, 10, w!("英雄"));
        let initial = memory().0;
        let first = Instant::now();
        let render = |n| {
            let hits = (0..n)
                .map(|i| Hit {
                    rank: (1, i),
                    path: format!(r"D:\游戏项目\英雄配置表_{i}.xlsx"),
                    folder: false,
                })
                .collect();
            search.state.engine.shared.reports.lock().unwrap()[0].hits = hits;
            search.state.refresh(h);
            assert_eq!(SendDlgItemMessageW(h, 11, LB_GETCOUNT, 0, 0), n as isize);
        };
        render(100);
        let mut r = zeroed();
        GetClientRect(h, &mut r);
        let frame = Bitmap::from_pixels(r.right, &vec![0; (r.right * r.bottom) as usize]).unwrap();
        let paint = || {
            SendMessageW(
                h,
                WM_PRINT,
                frame.dc as usize,
                (PRF_CLIENT | PRF_ERASEBKGND | PRF_CHILDREN) as isize,
            )
        };
        let handles = || GetGuiResources(GetCurrentProcess(), GR_GDIOBJECTS);
        paint();
        println!("first 100 results + frame {:?}", first.elapsed());
        for n in [1, 100] {
            render(n);
            paint();
        }
        let before = handles();
        let mut samples = Vec::new();
        for _ in 0..100 {
            render(1);
            paint();
            let start = Instant::now();
            render(100);
            paint();
            samples.push(start.elapsed());
        }
        samples.sort();
        let after = handles();
        println!("100 results, 7 visible, offscreen paint: p50 {:?}, p95 {:?}, GDI handles {before} -> {after}",samples[49],samples[94]);
        assert!(before > 0 && after <= before + 3);
        let painted = memory().0;
        search.state.hide(h);
        drop(frame);
        let hidden = memory().0;
        println!("process private bytes before first render {initial}, after 100 redraws {painted}, hidden {hidden}");
    }
}

#[test]
#[ignore = "opt-in DWM check over a controlled two-colour test window"]
fn desktop_backdrop() {
    if std::env::var_os("DESKQUBE_GLASS_TEST").is_none() {
        return;
    }
    use crate::*;
    use windows_sys::Win32::Graphics::Dwm::{
        DwmFlush, DwmGetWindowAttribute, DWMSBT_TRANSIENTWINDOW, DWMWA_SYSTEMBACKDROP_TYPE,
    };
    unsafe {
        let mut ptr = null_mut();
        let mut len = 0;
        assert_ne!(
            WTSQuerySessionInformationW(
                WTS_CURRENT_SERVER,
                WTS_CURRENT_SESSION,
                WTSSessionInfoEx,
                &mut ptr,
                &mut len
            ),
            0
        );
        assert!(len as usize >= size_of::<WTSINFOEXW>());
        let info = &*ptr.cast::<WTSINFOEXW>();
        let unlocked = info.Level == 1
            && info.Data.WTSInfoExLevel1.SessionFlags as u32 == WTS_SESSIONSTATE_UNLOCK;
        WTSFreeMemory(ptr.cast());
        assert!(unlocked, "requires an unlocked desktop");
        let _graphics = GraphicsRuntime::start().unwrap();
        let root = std::env::current_dir().unwrap().join("src");
        let search = super::Search::new(null_mut(), root.to_str().unwrap(), false).unwrap();
        let h = search.h;
        let state = &search.state;
        for term in ["工作笔记", "地图素材", "ext:lua", "英雄配置表"] {
            SetDlgItemTextW(h, 10, wide(term).as_ptr());
            state.hide(h);
        }
        let mut r = zeroed();
        GetWindowRect(h, &mut r);
        let (w, hgt) = (r.right - r.left, r.bottom - r.top);
        let x = (GetSystemMetrics(SM_CXSCREEN) - w) / 2;
        let coverage = (hgt * 3).min(GetSystemMetrics(SM_CYSCREEN) - 48);
        let y = (GetSystemMetrics(SM_CYSCREEN) - coverage) / 2;
        // Keep the contrast across WM_PAINT when the results window resizes.
        const SS_BLACKRECT: u32 = 4;
        const SS_WHITERECT: u32 = 6;
        const SS_NOTIFY: u32 = 256;
        let behind = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("Static"),
            null(),
            WS_POPUP | WS_CLIPCHILDREN | SS_NOTIFY | SS_BLACKRECT,
            x - 24,
            y - 24,
            w + 48,
            coverage + 48,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        assert!(!behind.is_null());
        let right_half = CreateWindowExW(
            0,
            w!("Static"),
            null(),
            WS_CHILD | WS_VISIBLE | SS_NOTIFY | SS_WHITERECT,
            w / 2 + 24,
            0,
            w / 2 + 24,
            coverage + 48,
            behind,
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        assert!(!right_half.is_null());
        ShowWindow(behind, SW_SHOWNA);
        UpdateWindow(behind);
        UpdateWindow(right_half);
        DwmFlush();
        assert_eq!(
            GetAncestor(
                WindowFromPoint(POINT {
                    x: x + w / 2,
                    y: y + hgt / 2
                }),
                GA_ROOT
            ),
            behind,
            "test backdrop obscured"
        );
        state.set_theme(h, "light");
        SetWindowPos(
            h,
            HWND_TOPMOST,
            x,
            y,
            w,
            hgt,
            SWP_SHOWWINDOW | SWP_NOACTIVATE,
        );
        UpdateWindow(h);
        let pump = || {
            let mut msg = zeroed();
            UpdateWindow(behind);
            UpdateWindow(right_half);
            while PeekMessageW(&mut msg, h, 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            DwmFlush();
            std::thread::sleep(Duration::from_millis(6));
        };
        // The non-activating test window starts with DWM's solid inactive material.
        SendMessageW(h, WM_NCACTIVATE, 1, 0);
        for _ in 0..20 {
            pump();
        }
        for (mode, results) in [("dark", false), ("light", false), ("dark", true)] {
            state.set_theme(h, mode);
            if results {
                SetDlgItemTextW(h, 10, w!("yx"));
                let id = state.engine.request(None);
                state.generation.set(id);
                {
                    let mut reports = state.engine.shared.reports.lock().unwrap();
                    reports[0].generation = id;
                    reports[0].hits = [
                        r"D:\游戏项目\英雄配置",
                        r"D:\游戏项目\策划表\英雄配置表.xlsx",
                        r"D:\游戏项目\脚本\英雄配置.lua",
                        r"D:\游戏项目\美术\英雄立绘.png",
                    ]
                    .into_iter()
                    .enumerate()
                    .map(|(i, path)| Hit {
                        rank: (1, i),
                        path: path.into(),
                        folder: i == 0,
                    })
                    .collect();
                }
                state.refresh(h);
                if animations_enabled() {
                    assert!(state.motion.get().is_some());
                }
            }
            SendMessageW(h, WM_NCACTIVATE, 0, 0);
            for _ in 0..5 {
                pump();
            }
            SendMessageW(h, WM_NCACTIVATE, 1, 0);
            let mut backdrop = 0i32;
            let hr = DwmGetWindowAttribute(
                h,
                DWMWA_SYSTEMBACKDROP_TYPE as u32,
                (&mut backdrop as *mut i32).cast(),
                4,
            );
            assert_eq!((hr, backdrop), (0, DWMSBT_TRANSIENTWINDOW));
            SetDlgItemTextW(h, 12, w!("已索引 138502 项   ·   7.2 MiB"));
            RedrawWindow(
                h,
                null(),
                null_mut(),
                RDW_ALLCHILDREN | RDW_INVALIDATE | RDW_UPDATENOW,
            );
            for _ in 0..28 {
                pump();
            }
            assert!(state.motion.get().is_none());
            assert_eq!(KillTimer(h, super::view::TRANSITION), 0);
            let Area(left, top, width, height) = rect(h);
            assert_eq!((left, top, width), (x, y, w));
            assert_eq!(height > hgt, results);
            assert!(height <= coverage);
            assert_eq!(
                GetAncestor(
                    WindowFromPoint(POINT {
                        x: x + w / 2,
                        y: y + hgt / 2
                    }),
                    GA_ROOT
                ),
                h
            );
            // DWM can still show the inactive solid material after the layout animation ends.
            let deadline = Instant::now() + Duration::from_secs(1);
            let frame = loop {
                let frame = Bitmap::capture(Area(x, y, w, height)).unwrap();
                let pixels = frame.pixels().unwrap();
                let sample = |col| pixels[(w * 9 + col) as usize] & 0xffffffu32;
                let (left, mid, right) = (sample(w / 4), sample(w / 2), sample(w * 3 / 4));
                if left != right && left != mid && mid != right {
                    println!("{mode}: backdrop pixels {left:06x} {mid:06x} {right:06x}");
                    break frame;
                }
                assert!(
                    Instant::now() < deadline,
                    "{mode}: no visible blending {left:06x} {mid:06x} {right:06x}"
                );
                pump();
            };
            if let Some(folder) = std::env::var_os("DESKQUBE_PREVIEW") {
                let suffix = if results { "glass-results" } else { "glass" };
                let path =
                    std::path::PathBuf::from(folder).join(format!("DeskQube-{mode}-{suffix}.png"));
                assert!(frame.save(path.to_str().unwrap()));
            }
        }
        ShowWindow(h, SW_HIDE);
        DestroyWindow(behind);
    }
}

#[test]
fn launcher_preview() {
    use crate::*;
    unsafe {
        let _graphics = GraphicsRuntime::start().unwrap();
        let root = std::env::current_dir().unwrap().join("src");
        let search = super::Search::new(null_mut(), root.to_str().unwrap(), false).unwrap();
        let h = search.h;
        let state = &search.state;
        let render = |mode: &str, query: &str, files: &[&str], suffix: &str| {
            state.set_theme(h, mode);
            SetDlgItemTextW(h, 10, wide(query).as_ptr());
            {
                let mut reports = state.engine.shared.reports.lock().unwrap();
                let report = &mut reports[0];
                report.entries = 138502;
                report.bytes = 7580000;
                report.hits = files
                    .iter()
                    .enumerate()
                    .map(|(i, path)| Hit {
                        rank: (1, i),
                        path: (*path).into(),
                        folder: i == 0,
                    })
                    .collect();
            }
            state.refresh(h);
            state.layout(h);
            let mut r = zeroed();
            GetClientRect(h, &mut r);
            let frame =
                Bitmap::from_pixels(r.right, &vec![0x807870; (r.right * r.bottom) as usize])
                    .unwrap();
            SendMessageW(
                h,
                WM_PRINT,
                frame.dc as usize,
                (PRF_CLIENT | PRF_ERASEBKGND | PRF_CHILDREN | PRF_NONCLIENT) as isize,
            );
            let pixels = frame.pixels().unwrap();
            assert!(pixels.len() > 50000);
            if let Some(folder) = std::env::var_os("DESKQUBE_PREVIEW") {
                let path =
                    std::path::PathBuf::from(folder).join(format!("DeskQube-{mode}-{suffix}.png"));
                assert!(frame.save(path.to_str().unwrap()));
            }
            pixels[pixels.len() / 2 + 20]
        };
        let files = [
            r"D:\WorkSpace\游戏项目\英雄配置",
            r"D:\WorkSpace\游戏项目\策划表\英雄配置表.xlsx",
            r"D:\WorkSpace\游戏项目\Assets\Scripts\英雄配置.lua",
            r"D:\WorkSpace\游戏项目\美术\英雄立绘.png",
            r"D:\WorkSpace\游戏项目\文档\英雄技能说明.pdf",
            r"D:\WorkSpace\游戏项目\文档\英雄更新记录.md",
            r"D:\WorkSpace\游戏项目\视频\英雄演示.mp4",
        ];
        render("light", "", &[], "idle");
        let light = render("light", "英雄", &files, "results");
        let dark = render("dark", "英雄", &files, "results");
        assert_ne!(light, dark);
        state.scope.replace(Some(super::worker::Scope {
            slot: 0,
            path: r"D:\WorkSpace\游戏项目".into(),
        }));
        render("dark", "yx", &files, "folder");
        state.scope.take();
        let mut more = files.to_vec();
        more.extend_from_slice(&files);
        more[2] = r"D:\WorkSpace\游戏项目\Assets\Scripts\Hero\Client\Game\Battle\VeryLongFolderNameForPreview\系统配置\数据\英雄配置.lua";
        render("dark", "英雄", &more, "scroll");
        render("dark", "无匹配", &[], "empty");
        render("dark", "", &[], "idle");
        for term in ["工作笔记", "地图素材", "ext:lua", "英雄配置表"] {
            SetDlgItemTextW(h, 10, wide(term).as_ptr());
            state.hide(h);
        }
        render("dark", "", &[], "history");
        render("light", "", &[], "history");
    }
}

#[test]
#[ignore = "cold/warm startup on the DeskQube checkout"]
fn startup_time() {
    use std::fs;
    fn cpu_ticks() -> u64 {
        use windows_sys::Win32::{
            Foundation::FILETIME,
            System::Threading::{GetCurrentProcess, GetProcessTimes},
        };
        unsafe {
            let (mut created, mut exited, mut kernel, mut user) = std::mem::zeroed();
            assert_ne!(
                GetProcessTimes(
                    GetCurrentProcess(),
                    &mut created,
                    &mut exited,
                    &mut kernel,
                    &mut user
                ),
                0
            );
            let ticks = |v: FILETIME| (v.dwHighDateTime as u64) << 32 | v.dwLowDateTime as u64;
            ticks(kernel) + ticks(user)
        }
    }
    let root = std::env::current_dir().unwrap();
    let cache = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .join(format!("SearchBench-{}", std::process::id()));
    fs::create_dir(&cache).unwrap();
    for warm in [false, true] {
        let start = Instant::now();
        let engine = super::worker::Engine::start(
            0,
            vec![root.to_str().unwrap().to_owned()],
            Some(cache.clone()),
        )
        .unwrap();
        let id = engine.request(Some(r"src\search\index\snapshot.rs".into()));
        let mut first = None;
        loop {
            {
                let reports = engine.shared.reports.lock().unwrap();
                let r = &reports[0];
                if r.generation == id {
                    assert_eq!(r.restored, warm);
                    if !r.hits.is_empty() {
                        first.get_or_insert_with(|| start.elapsed());
                    }
                    if !r.scanning {
                        assert_eq!(r.hits.len(), 1);
                        assert!(!r.cache_error && !r.limited);
                        println!(
                            "warm={warm} {} entries, first result {:?}, verified {:?}",
                            r.entries,
                            first.unwrap(),
                            start.elapsed()
                        );
                        break;
                    }
                }
            }
            assert!(start.elapsed().as_secs() < 60);
            std::thread::sleep(std::time::Duration::from_micros(250));
        }
        if warm {
            engine.request(None);
            std::thread::sleep(std::time::Duration::from_millis(300));
            let before = cpu_ticks();
            let start = Instant::now();
            std::thread::sleep(std::time::Duration::from_secs(3));
            println!(
                "idle CPU (one core) {:.3}%",
                (cpu_ticks() - before) as f64 / 100000. / start.elapsed().as_secs_f64()
            );
        }
    }
    let path = fs::read_dir(&cache)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    fs::remove_file(path).unwrap();
    fs::remove_dir(cache).unwrap();
}

#[test]
fn scope_ends_before_later_matching_block() {
    let mut ix = Index::new(r"D:\");
    let one = ix.insert(0, "only", true);
    let two = ix.insert(0, "other", true);
    ix.insert(one, "skip.txt", false);
    for i in 0..300 {
        ix.insert(two, &format!("some_{i}.asset"), false);
    }
    ix.insert(two, "目标文件.pdf", false);
    assert!(lookup(&ix, r"only\目标文件").is_empty());
    assert_eq!(lookup(&ix, r"other\目标文件"), [r"D:\other\目标文件.pdf"]);
}

#[test]
#[ignore = "optional real-directory scan, only aggregate counts and times are printed"]
fn directory_benchmark() {
    let root = std::env::var("DESKQUBE_BENCH_ROOT").unwrap_or_else(|_| {
        std::env::current_dir()
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned()
    });
    assert!(!root.is_empty() && std::path::Path::new(&root).is_dir());
    let start = Instant::now();
    let engine = super::worker::Engine::start(0, super::roots(&root).unwrap(), None).unwrap();
    for q in [
        "",
        "main.rs",
        "config",
        "配置",
        "yxpz",
        "ext:rs",
        "a",
        r"src\lib.rs",
        "xyz_123ABC_missing",
    ] {
        let mut us = Vec::new();
        let mut hits = 0;
        for _ in 0..if q.is_empty() { 1 } else { 21 } {
            let before = Instant::now();
            let req = engine.request(Some(q.into()));
            loop {
                {
                    let reports = engine.shared.reports.lock().unwrap();
                    let r = &reports[0];
                    if r.generation == req && !r.scanning {
                        us.push(before.elapsed().as_micros());
                        assert!(!r.limited && r.entries > 0);
                        if q.is_empty() {
                            println!(
                                "scan {:?}, {} entries, {} B, {:.1} B/entry, skipped={}",
                                start.elapsed(),
                                r.entries,
                                r.bytes,
                                r.bytes as f64 / r.entries as f64,
                                r.skipped
                            );
                        }
                        hits = r.hits.len();
                        break;
                    }
                }
                assert!(before.elapsed().as_secs() < if q.is_empty() { 300 } else { 5 });
                if q.is_empty() {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                } else {
                    std::thread::yield_now();
                }
            }
        }
        if !q.is_empty() {
            us.sort();
            println!("{q} hits={hits} p50 {} us p95 {} us", us[10], us[19]);
        }
    }
}

#[test]
fn large_directory_updates_and_case() {
    let mut ix = Index::new(r"D:\");
    let folder = ix.insert(0, "游戏", true);
    for i in 0..1500 {
        ix.insert(folder, &format!("icon{i}.png"), false);
    }
    let first = ix.insert(folder, "英雄.LUA", false);
    let second = ix.insert(folder, "英雄.lua", false);
    assert_eq!(ix.child(folder, "英雄.lua"), Some(second));
    ix.remove(second);
    assert_eq!(ix.child(folder, "英雄.lua"), Some(first));
    ix.remove(first);
    assert_eq!(ix.child(folder, "英雄.LUA"), None);
    let later = ix.insert(folder, "英雄.LUA", false);
    assert_eq!(ix.child(folder, "英雄.lua"), Some(later));
    assert_eq!(ix.child(folder, "ICON1465.PNG"), Some(1467));
    assert_eq!(ix.child(folder, "icon1465"), None);
    let other = ix.insert(0, "other", true);
    ix.insert(other, "test", false);
    for i in 0..600 {
        let name = format!("icon{i}.png");
        let old = ix.child(folder, &name).unwrap();
        ix.remove(old);
        let new = ix.insert(folder, &name, false);
        assert_eq!(ix.child(folder, &name), Some(new));
    }
    ix.remove(folder);
    assert_eq!(ix.child(0, "游戏"), None);
    assert!(lookup(&ix, "icon").is_empty());
}

#[test]
fn scattered_siblings_prefer_exact_case() {
    let mut ix = Index::new(r"C:\");
    let mut last = 0;
    for i in 0..2000 {
        last = ix.insert(0, &format!("Folder{i}"), true);
        ix.insert(last, "a.txt", false);
    }
    let other = ix.insert(0, "folder1999", true);
    assert_eq!(ix.child(0, "Folder1999"), Some(last));
    assert_eq!(ix.child(0, "folder1999"), Some(other));
    assert_eq!(lookup(&ix, "C:/Folder1999/a"), [r"C:\Folder1999\a.txt"]);
    ix.remove(other);
    assert_eq!(ix.child(0, "folder1999"), Some(last));
}

#[test]
fn pinyin_matches_dictionary() {
    use pinyin::ToPinyin;
    for c in char::MIN..=char::MAX {
        assert_eq!(syllable(c), c.to_pinyin().map(|p| p.plain()), "{c:?}");
    }
}

#[test]
fn mixed_aliases_and_path_case_across_pages() {
    let mut ix = Index::new(r"C:\");
    ix.insert(0, &"a".repeat(507), false);
    let folder = ix.insert(0, "AB中文Cd", true);
    let name = "UI英雄😀Preview.LuA";
    let file = ix.insert(folder, name, false);
    ix.trim();
    let path = r"C:\AB中文Cd\UI英雄😀Preview.LuA";
    assert_eq!(ix.path(file), path);
    assert_eq!(lookup(&ix, "uiyx😀pre"), [path]);
    assert_eq!(lookup(&ix, "uiyingxiong😀preview ext:lua"), [path]);
    assert_eq!(lookup(&ix, "uiyx😀preview.lua"), [path]);
    assert_eq!(lookup(&ix, "C:/AB中文Cd/uiyx"), [path]);
    assert!(ix.unchanged_file(file, name));
    assert!(!ix.unchanged_file(file, "UI英雄😀preview.LuA"));
    let matched = highlights(name, "uiyx😀pre");
    assert_eq!(matched.len(), 1);
    assert_eq!(matched[0], 0..9);
}

#[test]
fn sparse_capitals_and_alias_offsets() {
    let mut ix = Index::new(r"D:\");
    for i in 0..5000 {
        ix.insert(0, &format!("lowercase_{i:04}.txt"), false);
    }
    ix.trim();
    assert!(ix.bytes() < 149_000, "{} B", ix.bytes());
    for i in 0..80 {
        let name = format!("Test{i}英雄{}Z.txt", "a".repeat(177));
        let id = ix.insert(0, &name, false);
        assert_eq!(ix.path(id), format!("D:\\{name}"));
        assert_eq!(ix.child(0, &name), Some(id));
        for py in ["yx", "yingxiong"] {
            assert_eq!(lookup(&ix, &format!("test{i}{py}")), [ix.path(id)]);
        }
    }
}

#[test]
fn prefetched_directories_keep_all_entries() {
    use std::fs;
    let root = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .join(format!("SearchReadTest-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let mut files = Vec::new();
    for d in 0..25 {
        let path = root.join(format!("测试{d}"));
        fs::create_dir(&path).unwrap();
        for i in 0..[0, 1, 63, 64, 65, 129].get(d).copied().unwrap_or(1) {
            let name = path.join(format!("英雄{i}.lua"));
            fs::File::create_new(&name).unwrap();
            files.push(name);
        }
    }
    let engine =
        super::worker::Engine::start(0, vec![root.to_str().unwrap().into()], None).unwrap();
    let req = engine.request(Some(r"测试5\yingxiong128".into()));
    let start = Instant::now();
    loop {
        {
            let reports = engine.shared.reports.lock().unwrap();
            let r = &reports[0];
            if r.generation == req && !r.scanning {
                assert_eq!(r.skipped, 0);
                assert_eq!(r.entries, 25 + files.len());
                assert_eq!(r.hits.len(), 1);
                assert!(r.hits[0].path.ends_with(r"测试5\英雄128.lua"));
                assert!(!r.hits[0].folder);
                break;
            }
        }
        assert!(start.elapsed().as_secs() < 5);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    drop(engine);
    for path in files {
        fs::remove_file(path).unwrap();
    }
    for d in 0..25 {
        fs::remove_dir(root.join(format!("测试{d}"))).unwrap();
    }
    fs::remove_dir(root).unwrap();
}

#[test]
#[ignore = "lookup cost for directory notifications"]
fn change_lookup_benchmark() {
    for added in [false, true] {
        let mut ix = Index::new(r"D:\");
        let dir = ix.insert(0, "构建目录", true);
        let other = ix.insert(0, "其他", true);
        if added {
            ix.insert(other, "先扫描", false);
        }
        let offset = ix.len() as u32 + 1;
        for i in 0..50_000 {
            ix.insert(dir, &format!("item{i}.meta"), false);
        }
        ix.trim();
        let before = ix.bytes();
        let start = Instant::now();
        for i in 0..2000 {
            let id = i * 23;
            let name = format!("item{id}.meta");
            let n = ix.child(dir, &name).unwrap();
            assert_eq!(n, id + offset);
            ix.remove(n);
            ix.insert(dir, &name, false);
        }
        println!(
            "added={added}, 2000 changes in 50k siblings: {:?}, {before} B before, {} B after",
            start.elapsed(),
            ix.bytes()
        );
        assert_eq!(ix.len(), 50_000 + offset as usize - 1);
        assert_eq!(
            lookup(&ix, r"构建目录\item45977.meta"),
            [r"D:\构建目录\item45977.meta"]
        );
    }
}

#[test]
#[ignore = "index size and query time for primarily Chinese filenames"]
fn chinese_names_benchmark() {
    let mut ix = Index::new(r"D:\");
    let start = Instant::now();
    for i in 0..200_000 {
        ix.insert(0, &format!("英雄配置表_{i}.xlsx"), false);
    }
    ix.trim();
    println!("200k Chinese build {:?}, {} B", start.elapsed(), ix.bytes());
    for (q, n) in [
        ("英雄配置表", 100),
        ("yxpzb_199999", 1),
        ("yingxiongpeizhibiao_199999", 1),
        ("yingxiong", 100),
        ("英 ext:xlsx", 100),
        ("yx", 100),
        ("missing", 0),
    ] {
        let mut times = Vec::new();
        for _ in 0..21 {
            let start = Instant::now();
            let result = lookup(&ix, q);
            times.push(start.elapsed());
            assert_eq!(result.len(), n);
            if n == 1 {
                assert_eq!(result[0], r"D:\英雄配置表_199999.xlsx");
            }
        }
        times.sort();
        println!("{q} p50 {:?} p95 {:?}", times[10], times[19]);
    }
}

#[test]
#[ignore = "read-only scan of the local workspace, aggregate timings only"]
fn workspace_scan() {
    let root = std::env::current_dir().unwrap();
    let main = root.join(r"src\main.rs");
    let engine =
        super::worker::Engine::start(0, vec![root.to_str().unwrap().to_owned()], None).unwrap();
    for q in [
        "", "main.rs", "翻译", "config", "ext:rs", "desktop", "search", "a",
    ] {
        let t = Instant::now();
        let id = engine.request(Some(q.to_owned()));
        loop {
            {
                let reports = engine.shared.reports.lock().unwrap();
                let r = &reports[0];
                if r.generation == id && !r.scanning {
                    println!(
                        "{q:12} {:?}, {} entries, {} bytes, {} returned, {} skipped",
                        t.elapsed(),
                        r.entries,
                        r.bytes,
                        r.hits.len(),
                        r.skipped
                    );
                    assert!(r.entries > 20 && !r.limited && !r.offline);
                    if q == "main.rs" {
                        assert!(r
                            .hits
                            .iter()
                            .any(|hit| std::path::Path::new(&hit.path) == main));
                    }
                    break;
                }
            }
            assert!(t.elapsed().as_secs() < 180);
            std::thread::sleep(std::time::Duration::from_micros(200));
        }
    }
}

#[test]
#[ignore = "overflow a Windows directory notification buffer with real renames"]
fn watch_resumes_after_overflow() {
    use std::fs;
    use windows_sys::Win32::{Foundation::WAIT_OBJECT_0, System::Threading::WaitForSingleObject};
    let root = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .join(format!("SearchNotifyTest-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let mut w = super::watch::Watch::new(root.to_str().unwrap()).unwrap();
    let read = |w: &mut super::watch::Watch| {
        assert_eq!(
            unsafe { WaitForSingleObject(w.handle(), 3000) },
            WAIT_OBJECT_0
        );
        w.read().unwrap()
    };
    let a = root.join("甲".repeat(100));
    let b = root.join("乙".repeat(100));
    fs::File::create_new(&a).unwrap();
    // Leave the first completion unconsumed until queued rename pairs exceed 64 KiB.
    for _ in 0..120 {
        fs::rename(&a, &b).unwrap();
        fs::rename(&b, &a).unwrap();
    }
    let overflow = read(&mut w).is_empty() || read(&mut w).is_empty();
    fs::remove_file(&a).unwrap();
    let events = read(&mut w);
    drop(w);
    fs::remove_dir(root).unwrap();
    assert!(overflow);
    assert!(events.contains(&"甲".repeat(100)));
}

#[test]
fn real_directory_changes() {
    let root = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .join(format!("DeskQubeSearch-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let old = root.join("英雄配置");
    let new = root.join("已改名");
    let engine =
        super::worker::Engine::start(0, vec![root.to_str().unwrap().to_owned()], None).unwrap();
    let wait = |id, entries, hits| {
        let t = Instant::now();
        loop {
            let ready = {
                let lock = engine.shared.reports.lock().unwrap();
                let r = &lock[0];
                assert!(!r.offline, "directory watch failed");
                r.generation == id && !r.scanning && r.entries == entries && r.hits.len() == hits
            };
            if ready {
                return;
            }
            assert!(
                t.elapsed().as_secs() < 5,
                "timeout for generation {id}, {entries} entries, {hits} hits"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    };
    let first = engine.request(Some("yxpz".into()));
    wait(first, 0, 0);
    std::fs::create_dir(&old).unwrap();
    wait(first, 1, 1);
    std::fs::create_dir(old.join("已改名")).unwrap();
    wait(first, 2, 1);
    std::fs::rename(&old, &new).unwrap();
    wait(first, 2, 0);
    for _ in 0..100 {
        engine.request(Some("英雄".into()));
    }
    let last = engine.request(Some("已改名".into()));
    wait(last, 2, 2);
    std::fs::remove_dir(new.join("已改名")).unwrap();
    std::fs::remove_dir(new).unwrap();
    wait(last, 0, 0);
    drop(engine);
    std::fs::remove_dir(root).unwrap();
}

fn lookup(index: &Index, q: &str) -> Vec<String> {
    index
        .search(q, || false)
        .unwrap()
        .into_iter()
        .map(|hit| hit.path)
        .collect()
}

#[test]
fn cache_reconciles_offline_changes() {
    use std::fs;
    let base = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .join(format!("DeskQubeCacheTest-{}", std::process::id()));
    let root = base.join("data");
    let cache = base.join("cache");
    fs::create_dir(&base).unwrap();
    fs::create_dir(&root).unwrap();
    fs::create_dir(root.join("测试目录")).unwrap();
    fs::create_dir(root.join("测试目录").join("测试子目录")).unwrap();
    fs::create_dir(root.join("测试删除")).unwrap();
    let run = |expected: usize, restored: bool| {
        let engine = super::worker::Engine::start(
            0,
            vec![root.to_str().unwrap().to_owned()],
            Some(cache.clone()),
        )
        .unwrap();
        let req = engine.request(Some("测试".into()));
        let start = Instant::now();
        loop {
            {
                let lock = engine.shared.reports.lock().unwrap();
                let r = &lock[0];
                if r.generation == req && !r.scanning {
                    assert_eq!(r.restored, restored);
                    assert!(!r.cache_error);
                    assert_eq!(r.hits.len(), expected);
                    assert!(r
                        .hits
                        .iter()
                        .all(|hit| hit.folder && std::path::Path::new(&hit.path).is_dir()));
                    break;
                }
            }
            assert!(start.elapsed().as_secs() < 5);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    };
    run(3, false);
    fs::rename(root.join("测试目录"), root.join("测试改名")).unwrap();
    fs::remove_dir(root.join("测试删除")).unwrap();
    run(2, true);
    let file = fs::read_dir(&cache)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let old = fs::read(&file).unwrap();
    let ix = Index::new(root.to_str().unwrap());
    assert!(ix.save(&file, || true).is_err());
    assert_eq!(old, fs::read(&file).unwrap());
    fs::OpenOptions::new()
        .write(true)
        .open(&file)
        .unwrap()
        .set_len(3)
        .unwrap();
    run(2, false);
    run(2, true);
    let other = cache.join("Other.idx");
    fs::File::create_new(&other).unwrap();
    let pending = file.with_extension("idx.new");
    fs::File::create_new(&pending).unwrap();
    super::remove_snapshots(&cache).unwrap();
    assert!(!file.exists() && !pending.exists() && other.is_file());
    fs::remove_file(other).unwrap();
    fs::remove_dir(cache).unwrap();
    fs::remove_dir(root.join("测试改名").join("测试子目录")).unwrap();
    fs::remove_dir(root.join("测试改名")).unwrap();
    fs::remove_dir(root).unwrap();
    fs::remove_dir(base).unwrap();
}

#[test]
fn chinese_short_words_paths_and_ranking() {
    let mut ix = Index::new(r"D:\");
    let dir = ix.insert(0, "项目", true);
    ix.insert(dir, "Old英雄配置.lua.meta", false);
    ix.insert(dir, "英雄配置.LuA", false);
    ix.insert(0, "英雄.txt", false);
    ix.insert(dir, "英雄配置.lua.bak", false);
    ix.insert(0, "Other.JSON", false);
    let path = r"D:\项目\英雄配置.LuA";
    let related = lookup(&ix, "英雄配置.lua");
    assert_eq!(related.len(), 3);
    assert_eq!(related[0], path);
    for q in [
        "雄配 ext:lua",
        "yxPZ *.lua",
        "yingxiong ext:LuA",
        r"项目\英雄 ext:lua",
    ] {
        assert_eq!(lookup(&ix, q), [path], "{q}");
    }
    assert_eq!(lookup(&ix, "雄").len(), 4);
    assert_eq!(lookup(&ix, "配置")[0], path);
    assert_eq!(lookup(&ix, "OTHER"), [r"D:\Other.JSON"]);
    assert_eq!(lookup(&ix, "项目"), [r"D:\项目"]);
    assert_eq!(lookup(&ix, " *.json "), [r"D:\Other.JSON"]);
    assert_eq!(lookup(&ix, r"项目\").len(), 3);
    assert!(lookup(&ix, r"错误目录\英雄").is_empty());
    assert_eq!(lookup(&ix, r"D:\项目\*.lua"), [path]);
    assert_eq!(lookup(&ix, "hero 配置").len(), 0);
    assert!(lookup(&ix, "  ").is_empty());
    assert!(ix.search("abc", || true).is_none());
    ix.remove(dir);
    assert_eq!(lookup(&ix, "英雄"), [r"D:\英雄.txt"]);
    assert!(lookup(&ix, "yxpz").is_empty());
}

#[test]
fn explorer_search_scope_tracks_query_and_does_not_leak_into_history() {
    use crate::*;
    use std::path::Path;
    unsafe {
        let root = std::env::current_dir().unwrap().join("src");
        let search = super::Search::new(null_mut(), root.to_str().unwrap(), false).unwrap();
        let h = search.h;
        let s = &search.state;
        let path = root.join("search");
        let scoped = path.to_str().unwrap();
        s.set_scope(h, Some(scoped.to_owned()));
        assert_ne!(
            GetWindowLongW(GetDlgItem(h, 27), GWL_STYLE) as u32 & WS_VISIBLE,
            0
        );
        let wait = || {
            let t = Instant::now();
            loop {
                s.refresh(h);
                if !s.pending.get() && !s.engine.shared.reports.lock().unwrap()[0].scanning {
                    break;
                }
                assert!(t.elapsed() < Duration::from_secs(5));
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        wait();
        assert!(s.rows.borrow().is_empty());
        SetDlgItemTextW(h, 10, w!("ext:rs"));
        s.request(h);
        wait();
        assert!(s
            .rows
            .borrow()
            .iter()
            .any(|hit| hit.path.ends_with("snapshot.rs")));
        assert!(s
            .rows
            .borrow()
            .iter()
            .all(|hit| Path::new(&hit.path).starts_with(&path)));
        SendDlgItemMessageW(h, 27, BM_CLICK, 0, 0);
        wait();
        assert!(s
            .rows
            .borrow()
            .iter()
            .any(|hit| hit.path.ends_with("main.rs")));
        assert_eq!(super::State::query(h), "ext:rs");
        s.set_scope(h, Some(scoped.to_owned()));
        s.hide(h);
        assert_eq!(*s.recent.borrow(), ["ext:rs"]);
        assert!(s.scope.borrow().is_none());
        s.set_scope(
            h,
            Some(
                root.with_file_name("src_other")
                    .to_string_lossy()
                    .into_owned(),
            ),
        );
        assert!(s.scope.borrow().is_none());
    }
}

#[test]
fn late_explorer_folder_cannot_retarget_a_query() {
    use super::explorer::{Lookup, LOOKUP_TIMER};
    use crate::*;
    unsafe {
        let root = std::env::current_dir().unwrap().join("src");
        let search = super::Search::new(null_mut(), root.to_str().unwrap(), false).unwrap();
        let (h, s) = (search.h, &search.state);
        for hide in [true, false] {
            let folder = root.join("search").to_str().unwrap().to_owned();
            let (tx, rx) = std::sync::mpsc::channel();
            let job = std::thread::spawn(move || rx.recv().ok().map(|()| folder));
            assert_ne!(SetTimer(h, LOOKUP_TIMER, 15, None), 0);
            s.lookup.replace(Some(Lookup {
                job,
                start: Instant::now(),
            }));
            let generation = s.generation.get();
            SetDlgItemTextW(h, 10, w!("main.rs"));
            s.request(h);
            s.poll_folder(h);
            assert!(s.lookup.borrow().is_some());
            assert_eq!(s.generation.get(), generation);
            if hide {
                s.hide(h);
                tx.send(()).unwrap();
            } else {
                let mut lookup = s.lookup.take().unwrap();
                tx.send(()).unwrap();
                while !lookup.job.is_finished() {
                    assert!(lookup.start.elapsed() < Duration::from_secs(5));
                    std::thread::sleep(Duration::from_millis(1));
                }
                lookup.start -= Duration::from_secs(1);
                s.lookup.replace(Some(lookup));
                s.poll_folder(h);
                assert_eq!(super::State::query(h), "main.rs");
            }
            assert_eq!(KillTimer(h, LOOKUP_TIMER), 0);
            assert!(s.lookup.borrow().is_none() && s.scope.borrow().is_none());
            assert_ne!(s.generation.get(), generation);
            let after = s.generation.get();
            SendMessageW(h, WM_TIMER, LOOKUP_TIMER, 0);
            assert_eq!(s.generation.get(), after);
        }
    }
}

#[test]
fn folder_query_only_publishes_the_target_index() {
    use super::worker::Engine;
    use std::time::Duration;
    let src = std::env::current_dir().unwrap().join("src");
    let roots = ["shots", "search"].map(|dir| src.join(dir).to_str().unwrap().to_owned());
    let engine = Engine::start(0, roots.to_vec(), None).unwrap();
    let scope = engine.scope(roots[1].clone()).unwrap();
    assert_eq!(scope.slot, 1);
    let id = engine.request_in(Some("ext:rs".into()), Some(&scope));
    let t = Instant::now();
    loop {
        {
            let reports = engine.shared.reports.lock().unwrap();
            assert_ne!(reports[0].generation, id);
            if reports[1].generation == id && !reports[1].scanning {
                assert!(reports[1]
                    .hits
                    .iter()
                    .any(|hit| hit.path.ends_with("snapshot.rs")));
                break;
            }
        }
        assert!(t.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn absolute_folder_scope_is_exact_and_live() {
    let mut ix = Index::new(r"D:\Work");
    let target = ix.insert(0, "Hero", true);
    let sibling = ix.insert(0, "hero", true);
    let nested = ix.insert(target, "策划 表", true);
    ix.insert(sibling, "英雄.lua", false);
    ix.insert(nested, "英雄配置.lua", false);
    ix.insert(target, "英雄.txt", false);
    let path = r"D:\Work\Hero\策划 表\英雄配置.lua";
    assert_eq!(lookup(&ix, r"d:\work\Hero\yx ext:lua"), [path]);
    assert_eq!(
        lookup(&ix, r"D:\Work\hero\英雄"),
        [r"D:\Work\hero\英雄.lua"]
    );
    assert!(lookup(&ix, r"D:\Work\He\英雄").is_empty());
    assert!(lookup(&ix, r"E:\Work\Hero\英雄").is_empty());
    assert_eq!(lookup(&ix, r"D:\Work\Hero\英雄").len(), 2);
    ix.insert(nested, "英雄补充.txt", false);
    assert_eq!(lookup(&ix, r"D:\Work\Hero\英雄").len(), 3);
    ix.remove(nested);
    assert_eq!(
        lookup(&ix, r"D:\Work\Hero\英雄"),
        [r"D:\Work\Hero\英雄.txt"]
    );
}

#[test]
fn repeated_relative_queries_reuse_only_the_current_scope() {
    let mut ix = Index::new(r"C:\");
    let team = ix.insert(0, "Team", true);
    ix.insert(team, "Hero.lua", false);
    let other = ix.insert(0, "ArtTeam", true);
    ix.insert(other, "Hero.txt", false);
    for i in 0..256 {
        let folder = ix.insert(0, &format!("Folder{i}"), true);
        ix.insert(folder, "Other.txt", false);
    }
    assert_eq!(lookup(&ix, r"C:\Team\hero"), [r"C:\Team\Hero.lua"]);
    assert_eq!(lookup(&ix, r"Team\he").len(), 2);
    let polls = std::cell::Cell::new(0);
    let hits = ix.search("Team/hero", || {
        polls.set(polls.get() + 1);
        polls.get() > 16
    });
    assert_eq!(hits.map(|h| h.len()), Some(2));
    assert_eq!(lookup(&ix, r"C:\Team\hero"), [r"C:\Team\Hero.lua"]);
    assert_eq!(lookup(&ix, r"Team\hero").len(), 2);
    ix.remove(other);
    assert_eq!(lookup(&ix, r"Team\hero"), [r"C:\Team\Hero.lua"]);
    ix.insert(team, "Hero.png", false);
    assert_eq!(lookup(&ix, r"Team\hero").len(), 2);
}

#[test]
fn cached_folder_never_outlives_the_directory() {
    let mut ix = Index::new(r"C:\");
    let a = ix.insert(0, "Team", true);
    ix.insert(a, "英雄.lua", false);
    assert_eq!(lookup(&ix, r"C:\Team\英雄").len(), 1);
    assert_eq!(lookup(&ix, r"C:\Team\yx").len(), 1);
    ix.remove(a);
    assert!(lookup(&ix, r"C:\Team\yx").is_empty());
    let b = ix.insert(0, "Team", true);
    ix.insert(b, "英雄.txt", false);
    assert_eq!(lookup(&ix, r"C:\Team\yx"), [r"C:\Team\英雄.txt"]);
}

#[test]
fn mixed_case_deep_paths_survive_renames_and_trim() {
    for root in [r"D:\", r"D:\项目", r"D:\项目\"] {
        let mut ix = Index::new(root);
        assert_eq!(ix.path(0), root);
        let mut path = root.trim_end_matches('\\').to_owned();
        let mut parent = 0;
        for n in 0..65 {
            let name = format!("Hero配置{n}😀");
            parent = ix.insert(parent, &name, true);
            path.push('\\');
            path.push_str(&name);
            assert_eq!(ix.path(parent), path);
        }
        let old = ix.insert(parent, "main.rs", false);
        ix.remove(old);
        let id = ix.insert(parent, "Main.RS", false);
        ix.trim();
        assert_eq!(ix.path(id), format!(r"{path}\Main.RS"));
    }
}

#[test]
#[ignore = "materialization cost of indexed search result paths"]
fn result_path_benchmark() {
    let mut ix = Index::new(r"D:\WorkSpace");
    let mut parent = 0;
    for part in [
        "Project", "Assets", "Scripts", "配置", "Client", "UI", "Views",
    ] {
        parent = ix.insert(parent, part, true);
    }
    let first = ix.len() as u32 + 1;
    for i in 0..10_000 {
        ix.insert(parent, &format!("UiView_{i:04}.lua"), false);
    }
    ix.trim();
    assert_eq!(
        ix.path(first),
        r"D:\WorkSpace\Project\Assets\Scripts\配置\Client\UI\Views\UiView_0000.lua"
    );
    let mut times = [std::time::Duration::ZERO; 31];
    for time in &mut times {
        let start = Instant::now();
        for id in first..first + 10_000 {
            std::hint::black_box(ix.path(id));
        }
        *time = start.elapsed();
    }
    times.sort();
    println!("10k paths p50 {:?}, p95 {:?}", times[15], times[29]);
}

#[test]
fn suffix_search_keeps_late_shorter_prefixes() {
    let mut ix = Index::new(r"D:\");
    for i in 0..8000 {
        ix.insert(0, &format!("英雄配置表_{i}.xlsx"), false);
    }
    let shortest = ix.insert(0, "英.xlsx", false);
    let rows = lookup(&ix, "英 ext:xlsx");
    assert_eq!(rows.len(), LIMIT);
    assert_eq!(rows[0], ix.path(shortest));
}

#[test]
fn bounded_and_exact_hit_wins() {
    let mut ix = Index::new(r"C:\");
    for i in 0..500 {
        ix.insert(0, &format!("pic-{i}.png"), false);
    }
    ix.insert(0, "PIC", true);
    let hits = lookup(&ix, "pic");
    assert_eq!(hits.len(), LIMIT);
    assert_eq!(hits[0], r"C:\PIC");
    ix.insert(0, "皮城", false);
    for i in 0..LIMIT {
        ix.insert(0, &format!("pc_{i}"), false);
    }
    let prefix = lookup(&ix, "pc");
    assert_eq!(prefix.len(), LIMIT);
    assert!(prefix.iter().all(|p| p.starts_with(r"C:\pc_")));
}

fn memory() -> (usize, usize) {
    use windows_sys::Win32::System::{ProcessStatus::*, Threading::GetCurrentProcess};
    unsafe {
        let mut counters: PROCESS_MEMORY_COUNTERS_EX = std::mem::zeroed();
        counters.cb = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        assert_ne!(
            K32GetProcessMemoryInfo(
                GetCurrentProcess(),
                (&mut counters as *mut PROCESS_MEMORY_COUNTERS_EX).cast(),
                counters.cb
            ),
            0
        );
        (counters.PrivateUsage, counters.WorkingSetSize)
    }
}
#[test]
#[ignore = "release benchmark, 5 million synthetic entries"]
fn five_million() {
    let baseline = memory();
    let start = Instant::now();
    let mut ix = Index::new(r"E:\");
    for d in 0..50_000 {
        let dir = ix.insert(0, &format!("UnityProject-{d}"), true);
        for n in 0..99 {
            let name = match n {
                0 => format!("英雄配置表_{d}.xlsx"),
                1 => format!("Ui_Hero_{d}.lua"),
                2 => format!("Panel_{d}.prefab"),
                _ => format!("asset_{d:05}_{n:02}.png.meta"),
            };
            ix.insert(dir, &name, false);
        }
    }
    assert_eq!(ix.len(), 5_000_000);
    ix.trim();
    let bytes = ix.bytes();
    println!(
        "build {:?}, {} bytes, {:.1} B/entry",
        start.elapsed(),
        bytes,
        bytes as f64 / ix.len() as f64
    );
    assert!(bytes <= 200_000_000);
    let loaded = memory();
    println!(
        "process delta: private {} B, working set {} B",
        loaded.0.saturating_sub(baseline.0),
        loaded.1.saturating_sub(baseline.1)
    );
    for (q, count) in [
        ("a", LIMIT),
        ("a ext:lua", LIMIT),
        (r"UnityProject-49999\asset_", 96),
        (r"E:\UnityProject-49999\asset_", 96),
        (r"E:\UnityProject-49999\yx", 1),
        ("asset_ 49999", 96),
        ("ui_hero_31415.lua", 1),
        ("配置", LIMIT),
        ("英", LIMIT),
        ("yx", LIMIT),
        ("zz", 0),
        ("yxpzb", LIMIT),
        ("yingxiong", LIMIT),
        ("ext:lua", LIMIT),
        ("missing-123", 0),
    ] {
        let mut times = Vec::new();
        for i in 0..31 {
            let before = Instant::now();
            let rows = lookup(&ix, q);
            times.push(before.elapsed());
            if i == 0 && q.starts_with("E:") {
                println!("first {q} {:?}", times[0]);
            }
            assert_eq!(rows.len(), count, "{q}");
        }
        times.sort();
        println!("{q:20} p50 {:?} p95 {:?}", times[15], times[29]);
    }
    let mut changed = Vec::new();
    for i in 0..10_000 {
        changed.push(ix.insert(0, &format!("实时变更{i}.txt"), false));
    }
    assert_eq!(lookup(&ix, "实时变更").len(), LIMIT);
    println!("after 10000 changes: {} bytes", ix.bytes());
    assert!(ix.bytes() <= 200_000_000);
    for id in changed {
        ix.remove(id);
    }
    assert!(lookup(&ix, "实时变更").is_empty());
    let path = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .join(format!("SearchData-{}.idx", std::process::id()));
    assert!(!path.exists());
    let t = Instant::now();
    ix.save(&path, || false).unwrap();
    println!(
        "snapshot: {} bytes saved in {:?}",
        std::fs::metadata(&path).unwrap().len(),
        t.elapsed()
    );
    drop(ix);
    println!(
        "private bytes after releasing index: {}",
        memory().0.saturating_sub(baseline.0)
    );
    let t = Instant::now();
    let restored = Index::load(&path, r"E:\", 300_000_000, || false).unwrap();
    assert_eq!(restored.len(), 5_000_000);
    assert_eq!(lookup(&restored, "yxpzb").len(), LIMIT);
    println!("snapshot restored and queried in {:?}", t.elapsed());
    drop(restored);
    std::fs::remove_file(path).unwrap();
}
