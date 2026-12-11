# Kiểm chứng BG_PR3A v2.3.1

Hotfix sửa việc GUI gửi lệnh xếp ngay sau khi nhận diện PID và bỏ qua auto-arrange khi chọn riêng tài khoản. GUI và CLI dùng chung thao tác sắp xếp, với bước chờ đủ cửa sổ riêng của luồng mở GUI. Snapshot dùng thứ tự ưu tiên trong SQLite. Backend từ chối tập thiếu và cửa sổ không xác minh được.

| Kiểm tra | Kết quả |
| --- | --- |
| Cargo fmt, check, Clippy, Rust tests | PASS · 23 bài |
| GUI Linux trên Xvfb với IPC giả lập | PASS · mở nguội 2/5 rồi đủ 5, reuse, chỉ hai profile được chọn, timeout và thử lại, lỗi IPC, auto-arrange tắt, hủy |
| Khóa đồng thời và phạm vi | PASS · CLI bị chặn khi GUI đang chờ, cửa sổ ngoài tập và profile tắt giữ nguyên |
| CLI Scrolling và Floating | PASS với fixture IPC |
| Binary Linux x64 và runtime sẵn có | PASS · ELF64, checksum và smoke test `doctor` từ cùng thư mục cài |
| Umbriel thật | NOT_RUN · compositor không khởi tạo do thiếu DRM |
| Windows x64 | NOT_RUN · bản hotfix phát hành Linux x64 |

## Thay và quay lại binary

Đóng BG_PR3A, sao lưu binary hiện tại rồi thay `bg_pr3a` cạnh `worker/` và `runtime/`. Giữ dữ liệu cấu hình, SQLite, session và symlink. Khi cần quay lại, đóng BG_PR3A và khôi phục binary đã lưu.

Fixture GUI có thể chạy lại từ `tests/desktop-auto-arrange.py`. Các thay đổi tập trung vào luồng mở/xếp cửa sổ, phần trạng thái trong Inspector, bước workflow chung và xác minh Scrolling sau khi xếp.
