# BG_PR3A

## Quản lý nhóm ngay trong vòng gửi

Nhấp một dòng để chọn, Ctrl + nhấp để thêm hoặc bỏ từng dòng, Shift + nhấp để chọn một dải. Khi danh sách có tiêu điểm, Ctrl+A chọn tất cả kết quả đang lọc, Esc bỏ chọn. Nhấp đúp để mở chi tiết. Nền xanh lam và dấu tích cho biết dòng đã chọn. Bật, Tắt và Xóa chỉ áp dụng cho lựa chọn còn hiển thị. Xóa nhóm khỏi danh sách không rời nhóm trên Telegram.

**Kiểm tra danh sách** dùng tài khoản gửi khả dụng đầu tiên để xác minh các nhóm đang hiển thị mà không tham gia. Khi đã chọn dòng, nút chuyển thành **Kiểm tra đã chọn**. Xem bộ lọc xác minh để phân biệt liên kết sai, đích khác loại và nhóm không truy cập được. Thông tin riêng tư chưa được Telegram trả về sẽ để trống.

Trong lượt gửi, nếu Telegram xác nhận liên kết sai, hết hạn hoặc đích không phải nhóm, ứng dụng tắt dòng đó và chuyển nguyên tài khoản, hệ và mẫu sang nhóm chưa nhận tiếp theo. Lỗi mạng, FloodWait, chờ duyệt hoặc kết quả chưa rõ không kích hoạt gửi bù.

## Dùng hệ mẫu

1. Mở **Tin nhắn**, chọn tab A, B, C, D hoặc **+ Hệ**. Nhập hoặc dán tin rồi lưu ngay vào tab hiện tại. Khi đổi tab, ứng dụng giữ bản nháp trong phiên làm việc. Xóa hệ sẽ gỡ cả mẫu của hệ đó khỏi danh sách, giữ lại lịch sử gửi.
2. Đánh dấu hệ muốn dùng. Hệ trống tự tắt. Bỏ dấu để tạm ngừng dùng hệ mà vẫn giữ mẫu. Khi thêm mẫu đầu tiên, app dùng trạng thái đã lưu.
3. Chọn **Xoay hệ mỗi ngày** để lưu lựa chọn cho cả gửi thủ công và lịch. **Xem trước** hiển thị tài khoản, nhóm và mẫu. Bấm **Gửi** để chạy.

Trọng số mặc định là 2, 3, 1, 1 theo thứ tự A, B, C, D. Khi chỉ dùng A và B với 5 tài khoản, mỗi ngày có 2 tài khoản A và 3 tài khoản B. Khi bật cả bốn hệ với 5 tài khoản, phân bổ thay đổi từng ngày. Trong 7 ngày ổn định, tổng số lượt tài khoản theo hệ là 10, 15, 5, 5. Điều chỉnh trong phần tỷ lệ hoặc `posts.pool_weights`. Các công tắc được lưu ở `posts.enabled_pools`, chế độ tự động dùng khóa cũ `posts.daily_ab`.

## Soạn tin và gắn liên kết

Bôi đen chữ hoặc emoji để hiện ô liên kết. Dán URL HTTPS rồi Enter hoặc bấm **Áp dụng**. Ứng dụng tự bỏ cặp ngoặc ngoài khi dán `(URL)`. Đặt con trỏ trong liên kết để sửa hoặc gỡ. Các đoạn trùng chữ có thể trỏ tới những địa chỉ khác nhau.

Dán Markdown như `**[Tham gia](https://t.me/example1) và [Tham gia](https://t.me/example2)**`. App ưu tiên HTML có định dạng trùng với chữ đã sao chép. Dạng chữ thường như `Tham gia (https://t.me/example1)` được nhận diện theo dòng và vị trí emoji. Nếu cần chỉ rõ ranh giới, dùng Markdown hoặc bôi đen chữ rồi gắn link. Mở **Nhóm** để nhập danh sách, bấm từng thẻ trên màn hình chính để xem chi tiết.

## Gửi tin nhắn

Nhập nội dung ngay trên màn hình chính hoặc chọn mẫu có sẵn, chỉnh số nhóm nếu cần rồi bấm **Gửi**. Bấm **Thêm vào A** để lưu vào hệ A. Tin nhập trực tiếp chỉ dùng cho lượt thủ công, không thay đổi lịch gửi.

App tự chọn tài khoản gửi đang bật đã đăng nhập, bỏ qua tài khoản báo cáo và nhóm đã nhận trong vòng. Khi đến lượt, app kiểm tra thành viên và tham gia nếu cần. Một tin dùng được cho nhiều lượt. Chế độ luân phiên quay lại đầu danh sách khi hết mẫu. Telegram có thể yêu cầu chờ hoặc duyệt thành viên.


Ứng dụng Rust/egui quản lý lịch đăng nội dung được phép trong các nhóm Telegram. GUI và CLI dùng chung SQLite, cấu hình và worker Telethon. Workflow cố định đi từ tài khoản, nhóm và kho bài qua phân bổ, lịch, đăng bài, chụp ảnh và gửi báo cáo.

## Cài đặt

1. Giải nén gói đúng hệ điều hành và giữ `bg_pr3a`, `worker/` và `runtime/` cạnh nhau. Gói có CPython 3.12.12 và các thư viện Python đã khóa phiên bản. Worker không cần kết nối PyPI khi chạy.
2. Trên Windows, mở `BG_PR3A.exe` với trình điều khiển đồ họa hỗ trợ OpenGL. Trên Linux, chạy `./bg_pr3a` trong phiên X11 hoặc Wayland có OpenGL hoặc EGL. Chương trình có thể cần thư viện Mesa, X11, Wayland và XKB của hệ thống. Chế độ X11 cần thêm `libxkbcommon-x11.so.0` (`libxkbcommon-x11-0` trên Ubuntu/Debian). Dùng `ldd ./bg_pr3a` và `./bg_pr3a doctor` để kiểm tra. Gói Linux x64 được dựng trên Ubuntu 22.04.
3. Tạo API ID và API hash tại `my.telegram.org`. Vào **Cấu hình → API Telegram** để nhập API ID và API hash, rồi bấm **Lưu cấu hình API**. Bạn cũng có thể đặt `api_id` và `api_hash` trong mục `[telegram]` của `config.toml`. `TG_API_ID` và `TG_API_HASH` ghi đè từng giá trị trong tệp nếu được đặt. Giữ riêng `config.toml` nếu lưu hash trong đó. Cấu hình mẫu không có khóa thật.
4. Chạy `bg_pr3a doctor` để thử import Telethon, mở SQLite, xem hệ điều hành và executable Desktop được phát hiện. Lệnh này không gọi Telegram, không tham gia nhóm và không gửi tin.

Dữ liệu mặc định nằm tại `%LOCALAPPDATA%\bg_pr3a` trên Windows và `${XDG_DATA_HOME:-$HOME/.local/share}/bg_pr3a` trên Linux. Dùng `--data-dir <đường-dẫn>` hoặc `BG_PR3A_DATA` cho bản portable. Khởi động đầu tiên sinh `config.toml`. Dùng **Mở config** và **Nạp config** để áp dụng một bản TOML hợp lệ. `config --defaults --confirm` khôi phục cấu hình mặc định.


Trên Windows, mở giao diện bằng `BG_PR3A.exe`. Dùng `BG_PR3A-cli.exe` từ PowerShell hoặc terminal cho các lệnh trong README. Trên Linux, `bg_pr3a` dùng cho cả hai chế độ. Python worker chạy nền qua pipe.

### Nâng cấp lên v2.1

1. Thoát bản cũ và dừng daemon nếu đang chạy.
2. Giải nén **BG_PR3A-linux-x64.tar.gz** hoặc **BG_PR3A-windows-x64.zip** sang thư mục mới rồi mở binary mới.
3. Lần đầu dùng thư mục dữ liệu mặc định, BG_PR3A chuyển thư mục `telegram-rs` sang `bg_pr3a` và sửa đường dẫn nội bộ. Config, SQLite, bản thảo, lịch sử, ảnh, log và session được giữ. Nếu cả hai thư mục đã tồn tại, BG_PR3A dùng thư mục mới. Dùng `--data-dir` trỏ đến thư mục cũ để xem dữ liệu còn lại trước khi hợp nhất thủ công.
4. Nếu dùng portable, mở với cùng `--data-dir` như trước. Trước khi nâng schema, ứng dụng giữ bản chụp SQLite `state-before-schema-4-vN.db` trong thư mục dữ liệu. Đổi tên binary trong các shortcut hoặc script tự viết.

Linux có `bg_pr3a.desktop` và `bg_pr3a.svg` đi kèm. Đưa `bg_pr3a` vào PATH và cài desktop entry cùng icon theo cách của môi trường Desktop. Tùy chọn **Cấu hình → Bật biểu tượng khay** mặc định tắt. Trên Linux, khay cần Desktop hỗ trợ StatusNotifierItem; bộ chọn tệp cần XDG Desktop Portal với backend FileChooser. Có thể nhập đường dẫn ngay trên Inspector.

**Sao lưu nghiệp vụ** dùng `bg_pr3a backup THU_MUC_MOI` hoặc mục sao lưu trong menu Cấu hình. Bản sao bỏ API hash, session và trạng thái đăng nhập. Dùng `bg_pr3a restore THU_MUC_BACKUP THU_MUC_MOI` để phục hồi vào thư mục mới. Khi cần tiếp tục phiên Telegram, dùng cơ chế chuyển dữ liệu V2 hoặc dùng lại thư mục portable.

**Chẩn đoán** dùng `bg_pr3a doctor` hoặc Ctrl+K → Chẩn đoán worker để xem CPython, Telethon, schema session SQLite, phiên bản ứng dụng và commit build. Gói dùng Telethon 1.45.0, mở session schema 7/8 trên bản sao do worker quản lý.

### Build từ mã nguồn

```sh
python -m venv .venv
# Linux: . .venv/bin/activate
# Windows PowerShell: .\.venv\Scripts\Activate.ps1
python -m pip install setuptools==80.9.0 wheel==0.45.1
python -m pip install --no-deps --no-build-isolation --require-hashes -r worker/requirements.lock
cargo test --locked
python -m unittest discover -s worker -p "test_*.py"
cargo build --release --locked
```

Chỉ định executable của virtualenv qua `BG_PR3A_PYTHON` nếu chạy từ môi trường khác. CI dùng runner Windows x64 và Linux x64 native. Các job kiểm tra host triple, chạy fmt, Clippy, test, build, giải nén gói, gọi `doctor`, kiểm thử session giả schema 7/8 và mở GUI bằng binary đã đóng gói rồi tải gói cùng checksum. Xác minh trên Linux bằng `sha256sum -c SHA256SUMS` hoặc Windows bằng `Get-FileHash -Algorithm SHA256 .\BG_PR3A-windows-x64.zip`.

Để phát hành một phiên bản, tạo tag trỏ đến đúng commit đã qua hai job native, rồi chạy workflow **BG_PR3A Publish verified build** với ID lượt build và tag. Workflow phát hành kiểm tra commit và checksum, sau đó dùng lại gói đã kiểm thử.

## Xuất bản

1. Tại **Tài khoản**, nhập thư mục cha chứa mỗi profile trong một thư mục con riêng. Mỗi profile đăng bài cần một tệp Telethon `.session` đã xác thực. Chọn **Kiểm tra phiên** để xác nhận danh tính qua Telegram. Phiên gốc được đọc ở chế độ chỉ đọc khi tạo bản SQLite riêng cho worker. Tạo phiên Telethon thủ công bằng quy trình xác thực Telethon nếu profile chỉ có `tdata`. App không chuyển đổi `tdata` hay đọc `2FA.txt`.
2. Dán hoặc nhập danh sách trong **Nhóm**. Bật những nhóm và tài khoản sẽ sử dụng. Bấm **Tham gia nhóm** để tham gia trước nếu cần.
3. Trong **Kho bài**, lưu bài mới hoặc import TXT, CSV với cột `title,content,preset`, hoặc JSON là mảng các đối tượng bài. TXT tạo một mục văn bản cho mỗi dòng có nội dung. Sửa preset ngay ở mục mở rộng. Nhập biến trong bảng. JSON vẫn có trong mục Nâng cao, ví dụ

   ```json
   {
     "kenh_chinh": {"label": "Tài liệu", "url": "https://example.com"},
     "vung": "Miền Nam"
   }
   ```

   Biến tích hợp gồm `{{title}}` và `{{content}}`. Chọn media qua trình chọn tệp, kéo thả hoặc dán ảnh từ clipboard. App kiểm tra lại fingerprint của media trước khi gửi.
4. Chọn preset, số nhóm tối đa và chế độ bài. **Xem trước** hiển thị dự kiến. **Gửi** tự phân công tài khoản đang bật và đã đăng nhập. Đến lượt mỗi nhóm đang bật, công cụ kiểm tra thành viên, thử tham gia nếu cần rồi gửi nếu Telegram cho phép.
5. Nếu Telegram báo FloodWait, công cụ ghi thời điểm hết hạn chờ và không đổi tài khoản. Trạng thái `uncertain` cho biết có thể Telegram đã nhận yêu cầu; công cụ giữ nguyên hàng đợi và không tự gửi lại. Với bài văn bản, mở **Lịch sử → Cần đối soát** và nhập ID của tin để kiểm tra tác giả, nội dung và thời điểm với Telegram. Bài có media vẫn giữ trạng thái cần đối soát. Nhóm đang chờ đối soát được giữ lại để tránh gửi trùng.
6. Mục **Lịch chạy** hỗ trợ lịch theo múi giờ IANA, một lần, hằng ngày hoặc theo thứ ISO, với nhiều khung giờ. Bấm **Lưu lịch**. Mỗi lượt theo lịch dùng tài khoản, nhóm đang bật và preset hiện tại. GUI kiểm tra lịch khi mở. Bật `worker.background_enabled` và chạy `bg_pr3a daemon` nếu muốn chạy nền riêng. Tùy chọn **Chạy bù** chọn khung gần nhất.

Dashboard có hai thẻ Tài khoản và Nhóm, ba thẻ Kho bài, Chụp ảnh và Báo cáo, thanh Lịch chạy và Command Center. Chọn thẻ để mở Inspector bên phải. Kéo mép trái của Inspector để thay đổi chiều rộng. Bộ lọc nhóm và mục Inspector cuối cùng được lưu.

Danh sách nhóm mở ở bộ lọc **Tất cả** khi dùng lần đầu. Lượt đăng dùng thứ tự ưu tiên được lưu trong SQLite. Kéo tay nắm khi danh sách hiển thị theo thứ tự ưu tiên. Dùng Ctrl hoặc Shift để chọn nhiều dòng và đổi thứ tự hoặc bật/tắt hàng loạt trong menu danh sách. Việc tắt tài khoản giữ nguyên phiên và lịch sử.

| Phím tắt | Thao tác |
|---|---|
| Ctrl+K | Bảng lệnh |
| Ctrl+P | Xem trước lượt |
| Ctrl+L | Nhật ký theo ngày |
| Ctrl+, | Cài đặt API Telegram |
| Ctrl+Z / Ctrl+Shift+Z | Hoàn tác / làm lại thứ tự danh sách |

## Bằng chứng và báo cáo

Mục **Chụp ảnh** tạo PNG có nhãn **BIÊN NHẬN DO APP TẠO** từ ID nhóm, tin nhắn và giờ Telegram xác nhận. Để lưu ảnh Telegram Desktop thật, tự mở đúng profile và đúng bài, chụp đúng vùng cần thiết rồi gắn PNG tại Inspector. Có thể mở ảnh đang lưu hoặc tạo lại biên nhận. Các thao tác này không gọi gửi bài.

Mục **Gửi báo cáo** mặc định tắt.

1. Chọn **Đăng nhập bằng QR** và dùng Telegram trên thiết bị đang đăng nhập để quét mã từ mục Thiết bị. QR hết hạn sẽ đổi. Nhập 2FA ngay tại Inspector nếu được yêu cầu. Session báo cáo nằm riêng trong thư mục dữ liệu ứng dụng, không dùng `tdata` chính. User ID đã dùng để đăng bài không dùng được cho báo cáo và ngược lại.
2. Tài khoản báo cáo cần tham gia sẵn nhóm nhận. Dán liên kết nhóm, xác nhận phạm vi báo cáo rồi bấm **Xác minh và lưu nhóm**. Worker kiểm tra danh tính, thành viên và quyền gửi media trên nhóm đó trước khi lưu. Công cụ không join nhóm báo cáo tự động.
3. Chọn gửi sau lượt, sau mỗi ảnh hoặc cuối ngày theo giờ tùy chỉnh. Chọn ảnh riêng, ảnh tổng hợp từ các ảnh đã lưu hoặc cả hai. Sau đó bật nút tự động. Mặc định gửi các ảnh riêng thành album tối đa 10 mục, kèm một tin tổng kết riêng sau lượt. Tin gửi im lặng. Có thể chọn gửi ảnh dạng file. Khi nguồn chỉ có biên nhận, báo cáo giữ nhãn biên nhận trên PNG.
4. Mục **Nâng cao** chỉnh giờ và mẫu. Các biến là `{{date}}`, `{{time}}`, `{{account_count}}`, `{{group_count}}`, `{{success_count}}`, `{{failed_count}}`, `{{screenshot_count}}`, `{{rotation_progress}}` và `{{duration}}`. Số liệu xuất bản và trạng thái gửi được giữ riêng.
5. **Gửi thử** cần xác nhận và gửi một tin thật. **Gửi lại / đối soát** chỉ xử lý tác vụ báo cáo đã lưu. Khi kết quả chưa xác định, worker tìm mã đối soát trong tin nhắn của chính tài khoản tại nhóm nhận đã duyệt. Nếu chưa tìm được tin, tác vụ giữ trạng thái chưa xác định. Không có cơ chế tự gửi lại khi chưa đủ bằng chứng.

### Báo cáo từ bài đã đăng

Mở **Lịch sử**, lọc theo ngày, ID lượt hoặc từ khóa rồi chọn từng bài Telegram đã xác nhận, rồi bấm **Xem trước báo cáo đã chọn**. Inspector hiện nhóm nhận và nội dung gồm tiêu đề, nhóm, thời điểm và liên kết nếu có. Bấm **Gửi báo cáo đã xem** để gửi bằng tài khoản báo cáo. Báo cáo lựa chọn là văn bản và có thể chia thành nhiều tin nhắn. Khi cùng lựa chọn đã gửi, thao tác lại không nhân đôi. Lỗi hoặc kết quả chưa xác định được xử lý tại **Gửi báo cáo**.


### Mở Desktop và kiểm thử độc lập

- Trong Inspector **Tài khoản**, chọn **Mở tất cả cửa sổ** hoặc một tài khoản đang bật. Công cụ mở Telegram với workdir đã xác minh theo profile và giữ các tiến trình cùng workdir. Nếu thiếu executable hoặc tdata, trạng thái của từng tài khoản hiện ngay trong Inspector. Có thể hủy phần chưa bắt đầu.
- Trong **Chụp ảnh → Nâng cao · Test chụp ảnh**, chọn profile và dán link một tin có sẵn trong nhóm đã duyệt. Chọn **Mở bài trong Desktop**, tự đối chiếu đúng tài khoản và tin, rồi chọn **Chụp cửa sổ đã đối chiếu**. Windows dùng PrintWindow cho cửa sổ đã đối chiếu. Umbriel hỗ trợ nhận diện, xếp và đóng cửa sổ qua IPC. Với ảnh trên Umbriel hoặc compositor khác, gắn PNG đã đối chiếu thủ công.
- Trong **Báo cáo → Nâng cao · Test báo cáo**, chọn text, ảnh riêng, album tối đa 10 ảnh hoặc PNG vừa chụp. Bấm xác nhận để gửi nhãn `[TEST]` tới nhóm báo cáo đã duyệt. Ảnh, log và SQLite thử nằm tại `tests/` trong thư mục dữ liệu. Khi kết quả chưa rõ, lặp đúng nội dung và ảnh đã chọn để đối soát, tránh gửi trùng.
- Probe session cục bộ dùng `doctor --session "đường dẫn.session"`. Nguồn được mở chỉ đọc. Trên Windows, đường dẫn UNC, namespace thiết bị và đường dẫn quá dài trả lỗi rõ ràng. Phiên làm việc đã lưu được giữ.


### Điều khiển từng bước

Mở hàng **Điều khiển từng bước** trong Command Center để chuẩn bị lượt, xem trạng thái và chạy phần còn lại. Nếu ảnh thiếu, mở đúng bài từ Inspector **Chụp ảnh**, đối chiếu rồi chụp hoặc gắn PNG. Các bước ảnh có thể chạy lại trên run ID cũ. Trạng thái giao tin chưa rõ phải qua đối soát. Ảnh ghép dùng pixel gốc, lưu phiên bản PNG/JPEG và JSON mô tả vị trí nguồn. Sau khi đã gửi báo cáo, ghép lại ảnh giữ nguyên lịch sử báo cáo đã xác nhận.

Mục **Bố cục cửa sổ** trong Inspector tài khoản cho phép chọn preset, màn hình và khoảng cách. Bố cục tự chọn dùng kéo ô và góc resize. Windows dùng vùng làm việc của màn hình. Umbriel hiện cần cửa sổ floating vừa ô bố cục trên màn hình đích. Có thể chỉnh kích thước cửa sổ trước khi xếp. Lệnh đóng chuyển yêu cầu đóng bình thường đến các profile đã nhận diện trong registry của BG_PR3A. Telegram có thể thu xuống khay.

## CLI

| Lệnh | Thao tác |
|---|---|
| `run prepare` / `run status RUN` | Chuẩn bị snapshot và xem checkpoint |
| `run step RUN capture` / `run continue RUN` | Chạy một bước hoặc tiếp tục từ trạng thái đã lưu |
| `capture compose RUN` | Ghép theo ảnh đã xác nhận và tạo manifest |
| `arrange-windows` / `close-windows --confirm` | Sắp xếp hoặc yêu cầu đóng cửa sổ |
| `open-windows [--account 31]` | Mở Desktop cho tài khoản đã nhập và đang bật |
| `test capture --account 31 --link LINK [--confirm-visible]` | Mở tin có sẵn, sau đó chạy lại với cờ xác nhận để chụp |
| `test report --image anh.png --confirm` | Gửi báo cáo thử, lặp `--image` cho album |
| `test capture-report --account 31 --link LINK --confirm-visible --confirm` | Chụp cửa sổ đã đối chiếu và gửi ảnh khi chụp thành công |
| `status`, `doctor` | Trạng thái dữ liệu và chẩn đoán runtime |
| `preview > plan.json` | Xuất bản xem trước JSON, không gọi Telegram |
| `approve plan.json --confirm` | Duyệt kế hoạch sau khi đối chiếu lại với dữ liệu hiện tại |
| `start` | Chuẩn bị và chạy với nhóm và tài khoản đang bật |
| `start --approved-run 12` | Chạy đúng lượt đã duyệt |
| `reconcile 1 123` | Đối soát bài văn bản intent 1 với tin Telegram 123 |
| `pause`, `resume`, `stop` | Điều khiển lượt đang chạy |
| `capture 1` | Tạo lại biên nhận cho intent 1 |
| `capture 1 --attach anh.png --confirm` | Gắn PNG đã kiểm tra cho intent 1 |
| `history --day 2026-12-09 --csv report.csv` | Xuất lịch sử theo ngày địa phương |
| `logs --day 2026-12-09 --filter report` | Đọc log xoay theo ngày và tệp cũ đã nén |
| `report history`, `report preview` | Xem hàng đợi báo cáo và mẫu tổng kết |
| `report retry 1` | Gửi lại lỗi rõ ràng hoặc đối soát trạng thái chưa xác định |
| `report test --confirm` | Gửi một tin kiểm tra đến nhóm báo cáo đã xác nhận |

`state.db` giữ lịch sử và dữ liệu nghiệp vụ. `sessions/` chứa khóa truy cập Telegram, cần giữ ở thư mục dữ liệu cá nhân. `cache/`, `logs/`, `screenshots/` và `reports/` không nằm trong source. Không chia sẻ thư mục dữ liệu thật hoặc bản sao session. Log ứng dụng ghi tên sự kiện cố định, không ghi payload IPC, QR, mật khẩu hay link mời.

## Nhập, tham gia và đăng bài

**Dán danh sách**, **Nhập TXT** và thanh nhập nhóm chỉ lưu liên kết. **Tham gia nhóm** dùng một tài khoản đăng bài sẵn sàng cho mỗi nhóm đang bật. **Gửi** thực hiện việc tham gia khi đến lượt. Với link mời cần quản trị viên duyệt, app ghi trạng thái chờ.

V2.3.3 cần cập nhật cả binary và `worker/telegram_worker.py`. Giữ Python runtime, vendor và dữ liệu hiện có. Khi mở dữ liệu v2.3.2, ứng dụng tạo `state-before-schema-7-v6.db`. Để quay lại, đóng app, lưu bản sao dữ liệu mới và khôi phục binary, worker cũ cùng bản SQLite v6. Các tác vụ thành viên cũ được lưu dưới trạng thái đã đóng. Thời hạn FloodWait tiếp tục có hiệu lực.

## Umbriel trên Linux

Trong **Tài khoản → Bố trí cửa sổ**, chọn **Scrolling** để đưa profile được quản lý vào một workspace có tên riêng trên màn hình đang chọn. Độ rộng `0` chia theo viewport. Chọn độ rộng cố định khi muốn cuộn ngang. Ứng dụng kiểm tra tiến trình, profile, cửa sổ và workspace trước khi sắp xếp. Tên workspace, màn hình và độ rộng được lưu trong `[window_management]`. **Floating** tiếp tục dùng các bố cục có sẵn.

Trong **Chụp ảnh**, **Chụp riêng + ghép** ưu tiên chụp toplevel qua Wayland. Nếu compositor từ chối, BG_PR3A thử dùng `grim` để cắt đúng vùng cửa sổ đang hiển thị. **Chụp chung** đi thẳng qua màn hình đã chọn. **Toàn màn hình** chỉ khả dụng khi cửa sổ đã đối chiếu phủ kín output và kiểm tra vùng chụp thành công. Ảnh PNG gắn thủ công vẫn dùng được. `doctor` báo IPC, hình học output, tỉ lệ, giao thức và khả năng tìm thấy `grim`.

Để kiểm tra chụp, mở tin có sẵn từ Inspector, xác nhận tin đang hiển thị rồi bấm chụp. Hãy xem kích thước pixel thật trong kết quả thử. Việc chụp cần xác nhận của người vận hành. Bài đăng và báo cáo giữ các bước độc lập khi chụp lỗi.

## Phạm vi kiểm chứng và giới hạn

- Test mặc định sử dụng SQLite tạm và mock Telegram. Chưa thử tài khoản Telegram thật, đăng nhập QR/2FA qua mạng, join nhóm, gửi media/album, URL bài riêng tư hoặc FloodWait thật.
- Môi trường kiểm thử không khởi tạo được renderer của Umbriel 1.0.0 vì thiếu DRM. Kiểm thử IPC dùng tiến trình fixture. Đường chụp SHM, quyền, cửa sổ bị che, ngoài viewport và workspace ẩn cần kiểm tra tiếp trên Umbriel thật. Đường cắt vùng từ chối cửa sổ bị cắt hoặc giao vùng khác. Khi chưa chụp được, có thể gắn PNG đã đối chiếu.
- Ghép dùng ảnh riêng đã xác nhận. Chưa có một frame dùng chung cho nhiều cửa sổ, WebP, đổi kích thước theo yêu cầu hoặc khôi phục hình học tự động cho Scrolling trên Umbriel. Windows tiếp tục dùng chụp riêng Win32 sau xác nhận.
- Bản Linux build riêng từ Cargo cần đặt cạnh thư mục `worker/` và runtime của bản cài hiện tại. Giữ binary cũ để khôi phục. Chỉ thay binary khi BG_PR3A đã đóng và người dùng muốn cài bản mới. Kiểm tra ma trận của từng target trong báo cáo bàn giao.
