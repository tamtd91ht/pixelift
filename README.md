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

## Khoá API

Mở **Cài đặt** trong ứng dụng:

| Dịch vụ | Dùng cho | Lấy khoá |
|---|---|---|
| Claude (Anthropic) | Xem ảnh, lên kế hoạch chỉnh sửa | https://console.anthropic.com/ |
| Google Gemini / OpenAI / Black Forest Labs (chọn một) | Ghép, thêm, xoá, đổi nền | xem liên kết trong Cài đặt |

Thay cho khoá Claude, có thể chọn **Đăng nhập Claude Console**: cần công cụ `ant` của Anthropic
(`go install github.com/anthropics/anthropic-cli/v2/cmd/ant@latest`, hoặc bản Windows tại
https://github.com/anthropics/anthropic-cli/releases). Bấm "Đăng nhập", duyệt trong trình duyệt;
Pixelift xin token mới từ `ant` trước mỗi yêu cầu. Token gói Claude Pro/Max (`sk-ant-oat…`) không
dùng được cho ứng dụng này.

Khoá được lưu trong Windows Credential Manager, không nằm trong tệp nào của ứng dụng. Ảnh chỉ
được gửi đi khi bạn bấm gửi yêu cầu cho trợ lý, dưới dạng bản thu nhỏ đã bỏ metadata. Không có
khoá, phần chỉnh tay, tự động nâng cấp và xuất ảnh vẫn dùng bình thường.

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
nền). Phần gọi Claude và các dịch vụ tạo ảnh được viết theo tài liệu chính thức và có kiểm thử
ngoại tuyến, nhưng chưa được chạy với dịch vụ thật tại thời điểm phát hành bản đầu.
