# Nhật ký thay đổi BG_PR3A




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
