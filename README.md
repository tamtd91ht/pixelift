# Pixelift

Ứng dụng chỉnh ảnh cho Windows: ảnh **sống động, chân thực, tự nhiên**. Bạn viết điều muốn làm,
Claude xem ảnh và lên kế hoạch, engine Rust thực hiện chính xác ngay trên máy.

## Làm được gì

- **Trợ lý AI (chức năng chính).** Gõ yêu cầu bằng tiếng Việt:
  - "tăng sáng, ảnh ấm hơn một chút" → Claude đặt các thanh trượt, kèm lý do từng bước.
  - "xoá người đứng phía sau", "ghép người ở ảnh tham chiếu vào bên trái", "làm mờ hậu cảnh",
    "thay nền bằng ảnh tham chiếu", "tách nền trong suốt" → Claude chỉ ra vùng và cách đặt, **model
    chạy trên máy** thực hiện (tách chủ thể BiRefNet, lấp vùng xoá MI-GAN rồi dựng lại từng điểm ảnh
    từ kết cấu thật của chính ảnh). Người được ghép khớp ánh sáng, màu, hạt và có bóng đổ; Claude
    xem lại kết quả và chỉnh vị trí nếu cần. Sau khi ghép vẫn kéo thanh trượt để dời, đổi cỡ, hướng
    sáng, bóng. Sau khi làm mờ nền có thanh trượt **Độ mờ nền** để chỉnh mạnh nhẹ ngay, không chạy
    lại model.
  - Tô lên vật rồi bấm **Xoá vùng đã tô (trên máy)**: xoá không cần Claude, ảnh không rời máy.
  - Nội dung hoàn toàn mới (thêm một vật không có ở ảnh nào) dùng model tạo ảnh trực tuyến nếu
    có khoá; Pixelift chỉ ghép **vùng thay đổi** vào ảnh gốc, khớp màu và hạt.
  - Trò chuyện qua lại: trợ lý nhớ các tin nhắn trước về ảnh đang mở, nên có thể trả lời "sang
    trái chút", "đây là ảnh nền". Khi cần thêm gì (ảnh mẫu, vùng tô, một lựa chọn, model, khoá),
    câu trả lời có nút làm ngay việc đó: chọn ảnh mẫu là trả lời luôn. "Bắt đầu lại" xoá cuộc trò
    chuyện; mở ảnh khác bắt đầu cuộc mới.
- **Tự động nâng cấp** (không cần mạng): sửa điểm đen/trắng, cân bằng trắng, nhiễu, độ nét ở mức
  vừa phải.
- **Chỉnh tay**: phơi sáng, tương phản, vùng sáng/tối, cân bằng trắng, vibrance, khử nhiễu, làm
  nét, clarity, hạt. So sánh trước/sau (giữ phím `\` hoặc chia đôi), hoàn tác.
- **Xuất** JPEG / PNG / WebP, giữ EXIF và hồ sơ màu, đổi kích thước. Không bao giờ ghi đè ảnh gốc.
- **Tự nhận cấu hình máy** (CPU, GPU, VRAM) và hiển thị bậc đang chạy.

## Cài đặt

Chạy `Pixelift_0.1.0_x64-setup.exe` (tạo bằng `pnpm tauri build`, nằm trong
`target/release/bundle/nsis/`). Cài cho người dùng hiện tại, không cần quyền quản trị.

## Kết nối Claude và khoá dịch vụ tạo ảnh

Pixelift gọi Claude qua **Claude Code** (công cụ dòng lệnh `claude`), dùng gói Claude Pro/Max của bạn:

1. Cài Claude Code: https://claude.com/claude-code
2. Mở **Cài đặt** trong Pixelift, bấm **Lấy token (claude setup-token)**. Một cửa sổ dòng lệnh mở ra;
   đăng nhập trong trình duyệt rồi chép token `sk-ant-oat…` nó in ra.
3. Dán token vào ô **Token Claude**, bấm **Lưu**, rồi **Kiểm tra kết nối**.

Không lưu token thì Pixelift dùng tài khoản Claude Code đang đăng nhập sẵn trên máy. Model chọn
theo tên gọi tắt của Claude Code: `opus` (mặc định), `sonnet`, `haiku`, `fable`.

Xoá, ghép và đổi nền cần tải **model trên máy** một lần (Cài đặt › Model trên máy, khoảng 250 MB,
giấy phép MIT). Chỉ việc vẽ nội dung hoàn toàn mới mới cần khoá của một dịch vụ tạo ảnh (Google
Gemini, OpenAI hoặc Black Forest Labs).

Token và khoá được lưu trong Windows Credential Manager, không nằm trong tệp nào của ứng dụng. Ảnh
chỉ được gửi đi khi bạn bấm gửi yêu cầu cho trợ lý, dưới dạng bản thu nhỏ đã bỏ metadata. Không có
Claude Code, phần chỉnh tay, tự động nâng cấp và xuất ảnh vẫn dùng bình thường.

## Phát triển

Cần Rust (stable, MSVC), Node 20+, pnpm.

```bash
pnpm install
pnpm tauri dev          # chạy ứng dụng
cargo test --workspace  # kiểm thử engine và lớp AI (không cần mạng)
pnpm tauri build        # tạo bộ cài
```

Kiến trúc, quy tắc và các việc chưa làm: xem [CLAUDE.md](CLAUDE.md). Thư mục `.claude/` chứa
rules, skills, hooks và agents chuyên cho xử lý ảnh khi làm việc với Claude Code.

## Giới hạn hiện tại

Chưa có cắt/xoay, chỉnh tông cục bộ bằng cọ, RAW/HEIC, xuất 16-bit, upscale và phục hồi mặt.

- Model trên máy chạy bằng CPU trên máy không có GPU rời: xoá một người mất khoảng 40–60 giây,
  ghép khoảng 20–40 giây, cộng thời gian Claude xem lại (lần đầu mở model thêm khoảng 10 giây).
- Tách chủ thể cần khoảng 6 GB bộ nhớ trống trong lúc chạy. Nếu máy đang thiếu, Pixelift báo để
  bạn đóng bớt ứng dụng thay vì tự thoát.
- Tách chủ thể theo "vật nổi bật trong khung", không phân biệt từng đồ vật: khi khung xoá chạm vào
  cột, lan can hay vật mảnh khác, có thể mất luôn một phần vật đó. Khi ấy hãy tô đúng vật cần xoá rồi
  dùng "Xoá vùng đã tô".
- Người được ghép có bóng tiếp đất nhưng trên cỏ dưới nắng gắt bóng còn nhạt; kéo thanh "Bóng đổ"
  lên nếu cần.
- Vùng xoá rất lớn so với ảnh (nhiều hơn khoảng một phần tư khung hình) được dựng lại từ kết cấu
  xung quanh; với nền có cấu trúc phức tạp (chữ, hoa văn lặp, người đông) kết quả có thể lộ.

Phần gọi Claude qua Claude Code đã chạy thật. Các dịch vụ tạo ảnh được viết theo tài liệu chính
thức và có kiểm thử ngoại tuyến, nhưng chưa được chạy với dịch vụ thật.
