# Pixelift

Ứng dụng chỉnh ảnh cho Windows: ảnh **sống động, chân thực, tự nhiên**. Bạn viết điều muốn làm,
Claude xem ảnh và lên kế hoạch, engine Rust thực hiện chính xác ngay trên máy.

## Làm được gì

- **Trợ lý AI (chức năng chính).** Gõ yêu cầu bằng tiếng Việt:
  - "tăng sáng, ảnh ấm hơn một chút" → Claude đặt các thanh trượt, kèm lý do từng bước.
  - "ghép người ở ảnh tham chiếu vào bên trái", "xoá cột điện", "đổi nền thành bãi biển" → một
    model tạo ảnh thực hiện, Pixelift chỉ ghép **vùng thay đổi** vào ảnh gốc độ phân giải đầy đủ,
    khớp màu và hạt; mọi điểm ảnh khác giữ nguyên. Có thể tô vùng được phép thay đổi.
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

Việc ghép, thêm, xoá vật thể và đổi nền cần thêm khoá của một dịch vụ tạo ảnh (Google Gemini,
OpenAI hoặc Black Forest Labs, chọn một trong Cài đặt).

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

Chưa có cắt/xoay, chỉnh cục bộ bằng cọ, RAW/HEIC, xuất 16-bit, model chạy tại máy (upscale, tách
nền). Phần gọi Claude qua Claude Code đã chạy thật. Các dịch vụ tạo ảnh được viết theo tài liệu chính
thức và có kiểm thử ngoại tuyến, nhưng chưa được chạy với dịch vụ thật.
