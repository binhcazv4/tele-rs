# Kiểm chứng BG_PR3A v2.3.2

Source binary là commit `40c13ca`. Tag release thêm cập nhật hướng dẫn sử dụng.

| Kiểm tra | Kết quả |
| --- | --- |
| Cargo fmt/check/Clippy | PASS |
| Rust | PASS · 26 bài gồm nhập 300 mục, alias theo peer, phạm vi enabled, FloodWait, kết quả join chưa rõ và thu hồi quyền |
| Python worker | PASS · 12 bài |
| GUI mở và xếp | PASS · IPC giả lập trả lỗi tạm và metadata thiếu, mở nguội, mở sẵn, chọn riêng, timeout, lỗi IPC, auto-arrange tắt và hủy |
| GUI Inspector Nhóm | PASS · 300 mục fixture. 4 tài khoản và 299 nhóm đang bật tạo đúng 1196 cặp, hiển thị chờ Telegram |
| Migration và worker | PASS · database v2.3.1 chuyển sang schema 6, backup v5 đọc được, giữ quyền/ưu tiên/lịch sử và checksum tệp fixture. Worker mới chạy với runtime hiện có |
| Umbriel và Telegram thật | NOT_RUN · Cloud thiếu DRM. Các lời gọi thành viên dùng mock |
| Windows x64 | NOT_RUN |

Source v2.3.1 có thể thoát vòng chờ trước deadline bằng lỗi IPC hoặc cửa sổ vừa xuất hiện chưa đủ metadata. Fixture v2.3.2 kiểm tra đường lỗi ấy. Chưa có lỗi gốc từ máy người dùng để kết luận đây là nguyên nhân duy nhất.

Alias chỉ gộp khi peer đã được xác minh. Nếu nhóm giữ thiết lập hoặc quyền có xung đột, danh sách giữ dữ liệu và báo để kiểm tra. Invite khác nhau có thể còn là mục riêng đến khi Telegram trả bằng chứng cùng peer. Một lượt chưa rõ kết quả tham gia được giữ để đối chiếu server và không tự gửi lại yêu cầu.
