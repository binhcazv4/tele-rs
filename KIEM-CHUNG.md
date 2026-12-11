# BG_PR3A 2.3.0 · Kiểm chứng bản Linux local

Các bài kiểm thử dùng dữ liệu fixture trên thư mục tạm. Screenshot lấy từ cửa sổ ứng dụng đã chạy trên X11/Xvfb. Các bài kiểm thử IPC và chụp vùng dùng compositor và `grim` giả lập.

| Hạng mục | Kết quả | Bằng chứng |
| --- | --- | --- |
| Format, Cargo check, Clippy | PASS | `cargo fmt --check`, `cargo check --locked --offline --bin bg_pr3a`, `cargo clippy --locked --offline --all-targets -- -D warnings` |
| Rust | PASS | 23 test với `cargo test --locked --offline`, bao gồm tính độ rộng cột, tính vùng crop, chống gửi lại và tương thích dữ liệu |
| Python | PASS | 10 test với `python -m unittest discover -s worker -p 'test_*.py'` |
| Scrolling qua fixture IPC | PASS | 5 profile cùng tiêu đề về đúng thứ tự cột. Giữ nguyên cửa sổ ngoài phạm vi và từ chối workspace có cửa sổ ngoài phạm vi |
| Capture vùng qua fixture | PASS | Vùng 1124 × 662 từ output 1920 × 1080 có gốc âm và scale 1,25. Từ chối overlay, cửa sổ bị cắt và chụp toàn output trước khi cửa sổ phủ kín |
| Binary Linux x64 | PASS | `cargo build --release --locked --offline --bin bg_pr3a`. Kiểm tra ELF64 x86-64 và checksum. Binary local cần glibc 2.39 |
| Dữ liệu và runtime nâng cấp | PASS | Mở dữ liệu tạo từ v2.2.0, giữ nguyên schema 5 và file fixture, SQLite integrity check thành công. `doctor` gọi worker và Python đã có bằng đường dẫn tương đối tới binary |
| GUI release trên X11/Xvfb | PASS | Screenshot v2.2.0 làm mốc. Ảnh v2.3.0 ở 760×460, 1280×720, 1920×1080 và DPI 100%, 125%, 150%, 200%. Ảnh riêng cho sáu Inspector, Scrolling, chụp chung và điều khiển từng bước |
| Khởi động Umbriel 1.0.0 thật | FAIL | Renderer GLES2 dừng với `no DRM FD available` trong môi trường hiện tại |
| Scrolling, quyền capture SHM, chụp output trên Umbriel thật | NOT_RUN | Chưa khởi tạo được compositor. Chưa xác nhận hành vi cửa sổ bị che, ngoài viewport, workspace ẩn, tiêu điểm thay đổi hoặc nhiều output cùng lúc |
| Telegram thật | NOT_RUN | Chưa có phiên kiểm thử thực tế cho QR/2FA, bài đăng, chụp nội dung tin thật hoặc gửi báo cáo |
| Windows x64 bản 2.3.0 | NOT_RUN | Mã Win32 và workflow CI được giữ. Bàn giao vòng này ưu tiên binary Linux local |

## Phạm vi còn lại

- Chưa có xác minh tự động nội dung tin đang hiển thị trong Telegram Desktop. Việc lấy ảnh giữ bước người dùng đối chiếu tin. Khi backend từ chối có thể gắn ảnh đã đối chiếu.
- Chưa có chụp một frame dùng chung để cắt đồng thời nhiều cửa sổ, WebP, phục hồi hình học Scrolling hoặc resize cửa sổ Umbriel theo kích thước pixel yêu cầu.
- Các tương tác với compositor cần chạy checklist trên Umbriel có DRM trước khi nghiệm thu backend.

## Sử dụng binary

Đặt `bg_pr3a` cạnh `worker/` và `runtime/` của bản đã cài. Tắt BG_PR3A trước khi thay binary và giữ một bản sao binary hiện tại để khôi phục. Các dữ liệu người dùng nằm trong thư mục dữ liệu độc lập. Xác minh tệp nhận được bằng `sha256sum -c SHA256SUMS`.
