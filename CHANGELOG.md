# Nhật ký thay đổi BG_PR3A

## 2.0.0

- Đổi tên ứng dụng, cửa sổ, gói cài đặt và thư mục dữ liệu sang BG_PR3A.
- Tự chuyển dữ liệu mặc định từ `telegram-rs` sang `bg_pr3a` và cập nhật đường dẫn nội bộ trong config và SQLite.
- Nâng worker lên Telethon 1.45.0. Kiểm thử sao chép và mở session schema 7/8 bằng SQLiteSession.
- Giao diện đen, palette lệnh, cải tiến canvas và tổ chức lại Inspector.

## 0.2.1

- Ô lưu API ID và API hash trong Inspector, lịch sử bài đã đăng và báo cáo theo lựa chọn.
