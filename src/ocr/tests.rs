use super::*;

#[test]
fn prepare_small_and_large_text() {
    let mut pixels = vec![0x202020; 12 * 8];
    pixels[4 * 12 + 5] = 0xeeeeee;
    let (w, h, image) = prepare(12, 8, &pixels, 100, false);
    assert_eq!((w, h), (48, 40));
    assert_eq!(image.len(), w * h);
    assert_eq!(image[0], 255);
    assert!(image.iter().any(|&v| v < 150));
    let (w, h, image) = prepare(12, 8, &pixels, 12, true);
    assert_eq!((w, h, image.len()), (12, 8, 96));
    assert_eq!(image[4 * 12 + 5], 0);
    assert_eq!(image[0], 255);
    let (_, _, blank) = prepare(1, 1, &[0], 100, false);
    assert!(blank.iter().all(|&v| v == 255));
}

#[test]
fn text_spacing_and_language() {
    assert_eq!(clean("英 雄 配 置 ， 第 1 页 。"), "英雄配置，第 1 页。");
    assert_eq!(clean("项目 Build 2026 完 成"), "项目 Build 2026 完成");
    assert_eq!(clean("Item.No  Object test()"), "Item.No  Object test()");
    assert!(prefer_english("[ 12 ： 03 ] Error: Application.Load( )"));
    assert!(!prefer_english("构建 Build 2026 完成"));
}

#[test]
fn job_keeps_the_capture_position_and_releases_timer() {
    unsafe {
        let h = CreateWindowExW(
            0,
            w!("STATIC"),
            null(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        assert!(!h.is_null());
        let b = source("Test", 14, false);
        let mut app = App {
            owner: h,
            ..App::default()
        };
        let area = Area(-620, 100, b.w, b.h);
        start(h, &mut app.ocr, &b, area);
        let job = app.ocr.as_ref().unwrap();
        assert_eq!(job.area, area);
        let t = Instant::now();
        while !job.task.is_finished() {
            assert!(t.elapsed() < Duration::from_secs(15));
            std::thread::sleep(Duration::from_millis(5));
        }
        poll(&mut app);
        assert!(app.ocr.is_none());
        assert_eq!(KillTimer(h, 15), 0);
        DestroyWindow(h);
    }
}
unsafe fn source(text: &str, size: i32, dark: bool) -> Bitmap {
    let (b, _) = Bitmap::section(492, 2 * size + 8, null_mut()).unwrap();
    let f = CreateFontW(
        -size,
        0,
        0,
        0,
        400,
        0,
        0,
        0,
        1,
        0,
        0,
        5,
        0,
        w!("Microsoft YaHei UI"),
    );
    let old = SelectObject(b.dc, f);
    SetDCBrushColor(b.dc, if dark { 0x393331 } else { 0xffffff });
    let r = RECT {
        left: 0,
        top: 0,
        right: b.w,
        bottom: b.h,
    };
    FillRect(b.dc, &r, GetStockObject(DC_BRUSH));
    SetTextColor(b.dc, if dark { 0xd5cec4 } else { 0x242221 });
    SetBkMode(b.dc, TRANSPARENT as i32);
    let s = wide(text);
    TextOutW(b.dc, 6, 5, s.as_ptr(), s.len() as i32 - 1);
    SelectObject(b.dc, old);
    DeleteObject(f);
    b
}

#[test]
#[ignore = "requires installed Windows OCR languages"]
fn small_text() {
    unsafe {
        RoInitialize(RO_INIT_MULTITHREADED).unwrap();
        assert!(read(0, 1, &[]).is_err());
        assert!(read(2, 2, &[0]).is_err());
        assert!(read(i32::MAX, 1, &[]).is_err());
        println!(
            "languages: {:?}, limit {}",
            OcrEngine::AvailableRecognizerLanguages()
                .unwrap()
                .into_iter()
                .map(|l| l.LanguageTag().unwrap().to_string())
                .collect::<Vec<_>>(),
            OcrEngine::MaxImageDimension().unwrap()
        );

        for (text, size, dark) in [
            (
                "[10:23:45] FileNotFoundException: Could not find file",
                12,
                true,
            ),
            (
                "Scene.LoadAsset(System.String path) at D:/Game/Assets",
                13,
                true,
            ),
            ("启动失败，找不到指定的文件。", 12, true),
            ("项目设置  Build 2026  发布成功", 13, false),
            ("任务已完成，正在保存文件", 16, false),
            ("Hello World 1234", 18, false),
        ] {
            let b = source(text, size, dark);
            let got = read(b.w, b.h, &b.pixels().unwrap()).unwrap();
            println!("{}px {} => {:?}", size, text, got);
            assert!(
                got.split_whitespace().eq(text.split_whitespace()),
                "{got:?} != {text:?}"
            );
        }
        RoUninitialize();
    }
}
