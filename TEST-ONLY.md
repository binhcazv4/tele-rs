# BG_PR3A v2.3.3 · Gói kiểm thử cục bộ

Gói Linux x64 gồm binary và worker cập nhật. Dùng cùng thư mục `runtime/` và `worker/vendor/` của bản đã cài. Bản build local cần glibc 2.39 trở lên. Không dùng gói thử thay cho bản phát hành chính thức.

## Nghiệm thu

- Đã kiểm tra cục bộ: Rust integration, kiểm thử worker Python, GUI Xvfb và IPC Umbriel giả lập, chạy CLI với worker giả lập, nâng cấp database fixture 2.3.2 → schema 7.
- Chưa kiểm tra tham gia hoặc gửi bài với Telegram thật. Cần một profile publisher thử đã xác thực và nhóm thử cho phép nhận đúng một bài [TEST]. Chưa xác nhận receipt và thao tác mở bài từ Telegram thật.
- Umbriel thật thiếu DRM trong Cloud. Windows x64 chưa build.
- Bật quyền tham gia chỉ cho các nhóm và tài khoản được phép. Quyền đăng vẫn lưu riêng cho tài khoản đại diện.

## Cài và quay lại

Dừng BG_PR3A, sao lưu binary, worker và thư mục dữ liệu thử. Thay `bg_pr3a` và `worker/telegram_worker.py` cùng nhau. Schema 7 tạo bản sao `state-before-schema-7-v6.db` khi nâng từ v2.3.2. Giữ dữ liệu mới riêng nếu cần quay lại, rồi khôi phục binary, worker và SQLite v6 cùng lúc. Khôi phục v6 đưa dữ liệu về thời điểm trước nâng cấp.

## Ca kiểm thử Telegram còn chờ

Dùng đúng một profile publisher thử và một nhóm thử đã cấp quyền. Giữ các tài khoản, nhóm và lịch khác ngoài phạm vi. Đặt một bài có nhãn `[TEST]` và giới hạn lượt là một nhóm. Đối chiếu thành viên trên Telegram trước và sau, xác nhận chỉ có một tin mang nhãn thử, rồi đối chiếu peer, tài khoản, thời gian, Message ID và thao tác Mở bài trong biên nhận. Kiểm tra capture và report riêng khi bật.
