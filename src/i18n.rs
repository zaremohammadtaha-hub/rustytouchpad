//! Korean launcher and tray translations. Other languages retain their existing labels.

pub fn is_korean(lang: &str) -> bool {
    lang.trim().split(['-', '_']).next().is_some_and(|tag| tag.eq_ignore_ascii_case("ko"))
}

pub fn text(ko: bool, english: &str) -> &str {
    if !ko { return english; }
    match english {
        "Launcher" => "실행 도구",
        "Gestures" => "제스처",
        "Tuning" => "동작 조정",
        "Appearance" => "모양",
        "General" => "일반",
        "Gestures on" => "제스처 켜짐",
        "Gestures off" => "제스처 꺼짐",
        "Choose what every touchpad gesture does, for two, three and four fingers. Changes apply at once." => "두 손가락, 세 손가락, 네 손가락 제스처마다 동작을 지정하세요. 변경 사항은 즉시 적용됩니다.",
        "How far the fingers travel, how long a tap may last, and how big a level step is." => "손가락 이동 거리, 탭 시간, 단계별 볼륨 및 밝기를 조정하세요.",
        "The HUD capsule's theme, material and place. The tray icon follows the accent." => "HUD 표시창의 테마, 재질, 위치를 설정하세요. 트레이 아이콘은 강조 색을 따릅니다.",
        "Turn the gestures on, start with Windows, or reset everything." => "제스처를 켜거나 Windows와 함께 시작하도록 설정하고 모든 설정을 초기화하세요.",
        "Good to know" => "알아두세요",
        "TWO FINGERS" => "두 손가락",
        "THREE FINGERS" => "세 손가락",
        "FOUR FINGERS" => "네 손가락",
        "Volume and brightness steps repeat while you keep swiping in the same direction." => "같은 방향으로 계속 쓸면 볼륨과 밝기가 반복 조정됩니다.",
        "Every other action fires once per swipe, on its first step." => "다른 동작은 한 번 쓸 때 처음에 한 번만 실행됩니다.",
        "Two quick taps of the same finger count run its double-tap action (three fingers: previous track)." => "같은 손가락 수로 빠르게 두 번 탭하면 두 번 탭 동작이 실행됩니다 (세 손가락: 이전 트랙).",
        "Two-finger swipes are free for scrolling until you give them an action." => "두 손가락 쓸기에는 동작을 지정하기 전까지 스크롤을 사용할 수 있습니다.",
        "Set Windows' own 3- and 4-finger touchpad gestures to Nothing in Windows Settings so they don't run twice." => "중복 실행 방지를 위해 Windows 설정의 세·네 손가락 제스처를 아무것도 안 함으로 설정하세요.",
        "Swipe start distance (two and four fingers)" => "쓸기 시작 거리 (두 손가락 및 네 손가락)",
        "Step distance (between steps)" => "단계 간 이동 거리",
        "Three-finger swipe distance" => "세 손가락 쓸기 거리",
        "Level step (volume and brightness)" => "볼륨 및 밝기 조절 단위",
        "Longest tap time" => "최대 탭 시간",
        "Double-tap window (two, three and four fingers)" => "두 번 탭 간격 (두·세·네 손가락)",
        "Swap up / down swipe actions" => "위/아래 쓸기 동작 바꾸기",
        "Swap left / right swipe actions" => "왼쪽/오른쪽 쓸기 동작 바꾸기",
        "Unmute when the volume goes up" => "볼륨을 높이면 음소거 해제",
        "THEME" => "테마",
        "MATERIAL" => "재질",
        "POSITION" => "위치",
        "PREVIEW" => "미리 보기",
        "Show the HUD capsule" => "HUD 표시창 표시",
        "Auto uses the material of look.json. Glass materials let what is behind the capsule show through, with a brighter sheen and edge." => "자동은 look.json의 재질을 사용합니다. 유리 재질은 뒤쪽이 비치고 광택과 테두리가 강조됩니다.",
        "Gestures enabled" => "제스처 사용",
        "Start with Windows" => "Windows와 함께 시작",
        "Reset gestures to defaults" => "제스처 기본값으로 초기화",
        "Reset all settings" => "모든 설정 초기화",
        "Touchpad gestures for RustyFiles — github.com/zaremohammadtaha-hub/rustytouchpad" => "RustyFiles용 터치패드 제스처 — github.com/zaremohammadtaha-hub/rustytouchpad",
        "Settings are saved in %APPDATA%\\rustytouchpad\\settings.json." => "설정은 %APPDATA%\\rustytouchpad\\settings.json에 저장됩니다.",
        "The add-on sends nothing over the network and asks for no administrator rights." => "이 추가 기능은 네트워크로 데이터를 전송하지 않으며 관리자 권한을 요청하지 않습니다.",
        "Uninstall (--uninstall) removes the start-with-Windows entry and these settings." => "제거 (--uninstall) 시 Windows 시작 항목과 이 설정을 제거합니다.",
        "Windows' own three- and four-finger touchpad gestures should be set to Nothing in" => "Windows의 세 손가락 및 네 손가락 터치패드 제스처를 아무것도 안 함으로 설정하세요.",
        "Settings › Bluetooth & devices › Touchpad, otherwise both act on the same swipe." => "설정 › Bluetooth 및 장치 › 터치패드에서 설정하지 않으면 쓸기 동작이 중복됩니다.",
        "Open this launcher again from the tray icon, or with:  rustytouchpad.exe --launcher" => "트레이 아이콘 또는 rustytouchpad.exe --launcher 명령으로 다시 열 수 있습니다.",
        "Do nothing" => "아무것도 안 함",
        "Show desktop" => "바탕 화면 표시",
        "Last window" => "이전 창",
        "Next window" => "다음 창",
        "Minimize window" => "창 최소화",
        "Maximize / restore" => "최대화/복원",
        "Close window" => "창 닫기",
        "Lock the PC" => "PC 잠금",
        "Open RustyFiles" => "RustyFiles 열기",
        "File Explorer" => "파일 탐색기",
        "Windows Terminal" => "Windows 터미널",
        "Windows Settings" => "Windows 설정",
        "Screenshot" => "화면 캡처",
        "Next tab" => "다음 탭",
        "Previous tab" => "이전 탭",
        "New tab" => "새 탭",
        "Close tab" => "탭 닫기",
        "Reopen closed tab" => "닫은 탭 다시 열기",
        "Back" => "뒤로",
        "Forward" => "앞으로",
        "Zoom in" => "확대",
        "Zoom out" => "축소",
        "Find on page" => "페이지에서 찾기",
        "Copy" => "복사",
        "Paste" => "붙여넣기",
        "Undo" => "실행 취소",
        "Redo" => "다시 실행",
        "Select all" => "모두 선택",
        "Volume up (step)" => "볼륨 높이기 (단계)",
        "Volume down (step)" => "볼륨 낮추기 (단계)",
        "Mute / unmute" => "음소거/해제",
        "Brightness up (step)" => "밝기 높이기 (단계)",
        "Brightness down (step)" => "밝기 낮추기 (단계)",
        "Play / pause" => "재생/일시 정지",
        "Next track" => "다음 트랙",
        "Previous track" => "이전 트랙",
        "Stop media" => "재생 중지",
        "Tap" => "탭",
        "Double tap" => "두 번 탭",
        "Swipe up" => "위로 쓸기",
        "Swipe down" => "아래로 쓸기",
        "Swipe left" => "왼쪽으로 쓸기",
        "Swipe right" => "오른쪽으로 쓸기",
        "Follows RustyFiles' theme, colours and accent from look.json, live." => "look.json의 RustyFiles 테마, 색상, 강조 색을 실시간으로 따릅니다.",
        "Follows Windows' own dark or light theme and accent colour." => "Windows의 밝은/어두운 테마와 강조 색을 따릅니다.",
        "Light" => "밝게",
        "A light capsule with RustyFiles' accent colour." => "RustyFiles 강조 색을 적용한 밝은 표시창입니다.",
        "Dark" => "어둡게",
        "A dark capsule with RustyFiles' accent colour." => "RustyFiles 강조 색을 적용한 어두운 표시창입니다.",
        "Black" => "검정",
        "A nearly black capsule with RustyFiles' accent colour." => "RustyFiles 강조 색을 적용한 거의 검은 표시창입니다.",
        "Auto (look)" => "자동 (모양)",
        "Glass" => "유리",
        "Solid" => "단색",
        "Acrylic" => "아크릴",
        "Bottom centre" => "하단 중앙",
        "Top centre" => "상단 중앙",
        "Top right" => "상단 오른쪽",
        "Top left" => "상단 왼쪽",
        "Open RustyTouchpad…" => "RustyTouchpad 열기…",
        "Enabled" => "사용",
        "Exit" => "종료",
        _ => english,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn korean_locale_variants_and_english_fallback() {
        for code in ["ko", "ko-KR", "KO_kr", " ko "] {
            assert!(is_korean(code));
        }
        for code in ["en", "tr", "fa", "unknown", "kok"] {
            assert!(!is_korean(code));
        }
        assert_eq!(text(true, "Do nothing"), "아무것도 안 함");
        assert_eq!(text(true, "Reset all settings"), "모든 설정 초기화");
        assert_eq!(text(true, "HyperGlass"), "HyperGlass");
        assert_eq!(text(false, "Do nothing"), "Do nothing");
    }
}
