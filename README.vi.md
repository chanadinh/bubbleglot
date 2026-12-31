<p align="center"><img src="docs/banner.png" alt="BubbleGlot: truyện tranh bằng ngôn ngữ của bạn. Miễn phí, riêng tư, chạy trên máy của bạn."></p>
<p align="center">
  Dịch truyện tranh từ tiếng Anh sang tiếng Việt, miễn phí, ngay trên máy của bạn.<br>
  <a href="https://github.com/chanadinh/bubbleglot/releases/latest"><b>Tải về cho Mac và Windows</b></a> · <a href="README.md">English</a>
</p>

![Một trang truyện tiếng Anh và chính trang đó sau khi BubbleGlot dịch sang tiếng Việt](docs/before-after.jpg)

Kéo thả thư mục truyện vào, BubbleGlot sẽ tìm chữ, dịch bằng AI chạy trên máy bạn, xóa chữ tiếng Anh rồi viết chữ
tiếng Việt vừa khít từng bong bóng. Không cần tài khoản, không cần API key, không tốn tiền theo trang, và trang
truyện không bao giờ rời khỏi máy.

## Có gì hay?

- **Thoại tự nhiên.** AI xác định ai đang nói với ai trước rồi mới dịch, nên biết chọn tớ/cậu, tao/mày hay anh/em. Bạn có thể
  tả nhân vật bằng một câu ngắn.
- **Nhớ cốt truyện.** App tự tìm và giữ nguyên tên riêng, sang chương sau vẫn nhớ. Chỉ cần ghi một lần trong mục Story ai
  xưng hô với ai thế nào, ví dụ "Saito to the old director: cháu/bác", là trang nào cũng dịch theo.
- **Học theo văn phong của bạn.** Sửa một câu thoại, các trang sau sẽ dịch theo cách đó. App cũng học được từ những
  trang bạn đã dịch sẵn.
- **Dịch được cả truyện 18+.** Các công cụ dịch online thường từ chối hoặc nói giảm thoại người lớn. Model gợi ý không bị
  kiểm duyệt và chạy ngay trên máy, nên bạn dịch, sửa từng câu và viết chữ hoàn toàn riêng tư. Chỉ dành cho người từ
  18 tuổi, và tuyệt đối không dùng cho nội dung tình dục có trẻ vị thành niên.
- **Chữ đúng kiểu truyện tranh.** Chữ xếp theo hình bong bóng, khung vuông ra khung vuông; tiếng hét, suy nghĩ, thì
  thầm có font riêng.
- **Xóa chữ trên tranh.** Chữ nằm trên hình được xóa và phần tranh phía sau được vẽ lại. Có thể dùng thêm FLUX.2,
  cũng chạy ngay trên máy.
- **Nhẹ.** Chỉ khoảng 6 MB, viết bằng Rust, không cần cài Python, tự cập nhật.

**Dịch cả âm thanh.** Từ phiên bản tới, 2.5.0: âm thanh vẫn là âm thanh, bong bóng gai giữ nguyên hình, và có sẵn font
truyện tranh miễn phí.

![Hai khung tranh trước và sau khi dịch: SCRUB và ROLF thành tiếng Việt, bong bóng gai giữ nguyên hình](docs/sounds.jpg)

![Cửa sổ BubbleGlot với trang gốc bên cạnh trang tiếng Việt](docs/window.jpg)

## Máy cần gì?

| | Mac | Windows |
|---|---|---|
| **Hệ điều hành** | macOS 14 trở lên | Windows 10 (22H2) hoặc 11, bản 64-bit |
| **Máy** | Chip Apple (M1 trở lên) | Card đồ họa 8 GB để chạy nhanh; không có vẫn chạy được nhưng chậm |
| **RAM** | 16 GB | 16 GB |
| **Ổ cứng trống** | 8 GB | 12 GB |
| **FLUX vẽ lại tranh** (tùy chọn) | macOS 26, thêm 5 GB ổ cứng | thêm 5 GB ổ cứng và card đồ họa có Vulkan |

Phần lớn là do model AI, chiếm khoảng 6 GB RAM; bản thân app chỉ khoảng 6 MB. Máy 8 GB RAM thì chọn model Ollama nhỏ hơn
trong Options, bản dịch sẽ đơn giản hơn. Chỉ cần mạng khi cài đặt, cập nhật và tải model.

Mình mới thử trên MacBook Air M2 16 GB. Cột Windows chưa được thử trên PC thật.

## Cài đặt

1. **Cài BubbleGlot.**
   - **Mac (chip Apple):** dán lệnh này vào Terminal:

     ```
     curl -fL https://github.com/chanadinh/bubbleglot/releases/latest/download/BubbleGlot-Mac.zip -o /tmp/BubbleGlot.zip && ditto -x -k /tmp/BubbleGlot.zip /Applications && open /Applications/BubbleGlot.app
     ```
   - **Windows 10/11:** chạy [BubbleGlot-Setup.exe](https://github.com/chanadinh/bubbleglot/releases/latest/download/BubbleGlot-Setup.exe).
     Nếu Windows cảnh báo, chọn More info rồi Run anyway. Bản Windows còn mới, có lỗi thì
     [báo mình nhé](https://github.com/chanadinh/bubbleglot/issues).
2. **Cài [Ollama](https://ollama.com)** và tải model (khoảng 6 GB):

   ```
   ollama pull hf.co/llmfan46/Qwen3.5-9B-Ultra-Uncensored-Heretic-GGUF:Q4_K_M
   ollama cp hf.co/llmfan46/Qwen3.5-9B-Ultra-Uncensored-Heretic-GGUF:Q4_K_M heretic
   ```

   Model Ollama khác cũng dùng được, chọn trong Options.
3. **Kéo thả thư mục** ảnh PNG, JPG hoặc WebP vào app rồi bấm Translate. Muốn dịch vài trang thì tích chọn các trang đó.

Kết quả nằm trong thư mục bên cạnh, tên có thêm `-translate`; ảnh gốc không bị thay đổi. Trên MacBook Air M2 16 GB,
mỗi trang mất khoảng 1 đến 3 phút.

## Lưu ý

- Truyện gốc phải là tiếng Anh. Ngoài tiếng Việt, app còn dịch sang tiếng Indonesia, Tây Ban Nha, Bồ Đào Nha
  (Brazil), Pháp, Đức và Ý. AI vẫn có lúc dịch sai, nên hãy đọc lại trước khi chia sẻ. Bấm vào bong bóng để sửa.
- Font truyện tranh miễn phí có sẵn trong app, đủ dấu tiếng Việt. Muốn dùng font riêng thì xem mẫu [fonts.json](fonts.json).
- Hãy dùng cho những truyện bạn có quyền dịch.

Thấy hữu ích thì cho mình xin một star để nhiều người biết đến hơn nhé. Chi tiết khác có trong
[README tiếng Anh](README.md).

Trang manga ở đầu trang là của Ringoya, dùng khi đã được cho phép; bản tiếng Anh của ichigo.moe, bản tiếng Việt do
BubbleGlot dịch. Hai khung tranh có âm thanh trích từ *Give My Regards to Black Jack* của SHUHO SATO, đã được BubbleGlot
dịch sang tiếng Việt. Các hình này không thuộc giấy phép MIT của app.

Truyện trong hình cửa sổ app: [Pepper&Carrot](https://www.peppercarrot.com) tập 6 của David Revoy,
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/), đã được BubbleGlot dịch sang tiếng Việt.
