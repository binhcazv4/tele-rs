# Nhật ký thay đổi BG_PR3A

## Kế hoạch bản tiếp theo

- Chọn nhóm ngay trong danh sách vòng gửi như trình quản lý tệp. Nhấp thường chỉ giữ dòng vừa nhấp, Ctrl + nhấp thêm hoặc bỏ từng dòng, Shift + nhấp chọn dải theo thứ tự hiển thị. Ctrl+A chọn tất cả dòng đang hiển thị, Esc bỏ chọn khi danh sách có tiêu điểm.
- Dòng được chọn có nền xanh lam và dấu tích, giữ viền và chữ báo lỗi hoặc chờ. Hiện số nhóm đã chọn cùng nút Bật, Tắt, Xóa ngay trên danh sách. Chỉ áp dụng cho các dòng đang chọn và còn hiển thị.
- Tinh gọn Tin nhắn thành bốn tab A/B/C/D. Mỗi tab chỉ hiện và lưu mẫu của hệ đó. Giữ bản nháp khi đổi tab.
- Bôi đen chữ hoặc emoji thì hiện ngay ô nhập liên kết cho đúng đoạn đã chọn. Tự bỏ khoảng trắng và ngoặc ngoài khi dán (URL).
- Bỏ mục Biến khỏi giao diện, giữ dữ liệu mẫu cũ.
- Khi có yêu cầu triển khai, làm toàn bộ kế hoạch trong một đợt, chỉ kiểm thử trọng điểm và tránh build lặp.
- Khi Telegram xác nhận liên kết sai hoặc trỏ tới người dùng hay bot, tự tắt nhóm, tô đỏ và lưu lý do. Giữ nguyên tài khoản, hệ và nội dung đã phân công, tự gửi bù ngay trong lượt sang nhóm đang bật tiếp theo chưa nhận trong vòng và chưa được phân cho vị trí khác.
- Nếu nhóm thay thế cũng sai, tiếp tục đến khi đủ số nhóm hoặc hết đích hợp lệ. Ghi nhận từng lần thay thế để tránh gửi trùng sau khi khởi động lại. Lỗi mạng, FloodWait, chờ duyệt và kết quả gửi chưa rõ không kích hoạt tự tắt hay gửi bù.
- Đặt nút **Xóa** ở mép phải từng dòng trong danh sách nhóm để thao tác ngay tại chỗ.
- Tô đỏ viền dòng nhóm và thông báo khi có lỗi, kể cả khi nhóm nằm trong lượt tiếp theo. Ưu tiên màu lỗi thay cho màu vàng của hàng đợi.

- Đặt nút xóa dễ tìm ngay trong danh sách nhóm, tài khoản, mẫu tin nhắn và hệ. Thao tác gỡ tài khoản khỏi ứng dụng giữ lại tài khoản Telegram và lịch sử gửi.
- Thêm nút kiểm tra danh sách nhóm qua Telegram và lọc theo kết quả. Hiện tên, ID nhóm và thời điểm xác minh khi có.
- Phân biệt nhóm đã xác minh, liên kết sai hoặc hết hạn, liên kết trỏ đến đối tượng khác, nhóm không truy cập được và mục chưa xác minh. Lỗi mạng hoặc FloodWait giữ trạng thái chưa xác minh để kiểm tra lại.

- Cho phép tạo thêm hệ mẫu tùy ý và lưu trọng số từng hệ. Giữ mẫu A/B hiện có với trọng số mặc định 2 và 3.
- Tự phân bổ lại tài khoản gửi đang bật và đã đăng nhập khi thêm, bớt tài khoản hoặc thay đổi hệ. Ví dụ với trọng số A/B/C là 2/2/1, phân 10 tài khoản thành 4/4/2.
- Xoay hệ công bằng theo ngày và xoay mẫu độc lập trong từng hệ. Khi phải làm tròn, luân phiên phần dư để tỷ lệ dài hạn bám sát trọng số.

## 2.3.3

- Bỏ cấp quyền từng cặp và duyệt phạm vi lịch trong app. Bắt đầu tự phân công tài khoản đang bật đã đăng nhập và dùng các nhóm đang bật.
- Khi đến lượt, app kiểm tra thành viên, tự tham gia nếu cần và gửi khi Telegram cho phép.
- Danh sách vòng cuộn theo nhóm. Giữ tên tài khoản, thời điểm gửi, link và ảnh từ biên nhận.
- Schema 7 lưu tác vụ thành viên cũ, thời hạn chờ Telegram và chi tiết thử lại. Sao lưu SQLite v6 trước khi nâng cấp.

## 2.3.2

- Auto-arrange chờ hai snapshot cửa sổ ổn định và tiếp tục khi IPC Umbriel tạm lỗi trong lúc mở nguội.
- Nhập nhóm từ clipboard hoặc TXT độc lập với tham gia. SQLite giữ alias và trạng thái thành viên theo từng tài khoản.
- Đồng bộ các tài khoản và nhóm đang bật, dùng quyền tham gia đã duyệt. Lượt đồng bộ giữ tiến độ khi tạm dừng hoặc gặp FloodWait.
- Sao lưu SQLite trước khi nâng lên schema 6. Cập nhật binary và `worker/telegram_worker.py` cùng nhau.

## 2.3.1

- Chờ đủ cửa sổ profile thật trước khi tự sắp xếp Telegram Desktop. Dùng cùng backend với nút Sắp xếp và CLI.
- Hiển thị tiến độ chờ, lỗi từng profile và thao tác thử lại đúng phạm vi. Khi lỗi lúc xếp, thử lại trên các tiến trình hiện có.
- Kiểm tra workspace, màn hình, thứ tự cột và hình học sau khi xếp trên Umbriel.

## 2.3.0

- Tách dashboard thành dải sáu mô-đun, vùng vận hành có hàng đợi hoặc tiến độ và Inspector cuộn độc lập.
- Tổ chức lại các mục trong Inspector cho tài khoản, nhóm, kho bài, lịch, ảnh và báo cáo.
- Thêm đường IPC cho bố cục Scrolling trên Umbriel và backend chụp Wayland SHM với phương án cắt vùng output qua grim.
- Bổ sung thiết lập workspace, độ rộng cột và chế độ chụp vào TOML, giữ mặc định tương thích với cấu hình đã lưu.
- Kiểm thử Linux bằng fixture IPC và giao diện thực. Xác nhận trên Umbriel thật vẫn cần môi trường có DRM.

## 2.2.0

- Command Center có bước thu gọn, checkpoint SQLite và tiếp tục theo run ID.
- Bố cục cửa sổ Windows/Umbriel và tùy chọn đóng bình thường theo định danh tiến trình.
- Ghép PNG/JPEG theo pixel thật, manifest theo tin nhắn và phiên bản ảnh riêng.
- Giữ cấu hình 2.1.1 và chuyển SQLite lên schema 5, sao lưu trước nâng cấp.

## 2.1.1

- Sửa URI đọc session Windows cho đường dẫn canonical, thêm probe schema 7/8 từ runtime trong gói.
- Tách GUI Windows khỏi CLI console và giữ worker chạy ẩn.
- Mở nhanh profile Desktop đã bật, theo dõi tiến độ và hủy phần chưa mở.
- Thêm Capture/Report thử độc lập cùng CLI, log và dữ liệu thử riêng.

## 2.1.0

- Dashboard Bento theo bố cục 2+3 thẻ, lịch ngang, điều khiển lượt bên trái và Inspector bên phải.
- Duyệt phạm vi một lần, lưu thứ tự và trạng thái bật của tài khoản/nhóm; lượt đang chạy giữ kế hoạch đã lập.
- Di chuyển cơ sở dữ liệu lên schema 4 trong giao dịch. Giữ dữ liệu, session và nhật ký từ bản trước.
- Build và đóng gói Linux x64, Windows x64. CI kiểm tra gói đã giải nén bằng runtime kèm theo.

## 2.0.0

- Đổi tên ứng dụng, cửa sổ, gói cài đặt và thư mục dữ liệu sang BG_PR3A.
- Tự chuyển dữ liệu mặc định từ `telegram-rs` sang `bg_pr3a` và cập nhật đường dẫn nội bộ trong config và SQLite.
- Nâng worker lên Telethon 1.45.0. Kiểm thử sao chép và mở session schema 7/8 bằng SQLiteSession.
- Giao diện đen, palette lệnh, cải tiến canvas và tổ chức lại Inspector.

## 0.2.1

- Ô lưu API ID và API hash trong Inspector, lịch sử bài đã đăng và báo cáo theo lựa chọn.
