# Đóng góp cho CakCak · Contributing to CakCak

## Tiếng Việt

CakCak phát hành theo `GPL-3.0-or-later`. Chủ sở hữu bản quyền cũng dùng mã này trong các sản phẩm đóng nguồn của mình theo giấy phép riêng. Vì vậy mỗi đóng góp cần sự đồng ý sau.

Khi gửi pull request, hãy ghi vào phần mô tả câu: **"Tôi đồng ý với thỏa thuận đóng góp trong CONTRIBUTING.md."** Câu này có nghĩa là:

1. Bạn tự viết phần đóng góp, hoặc có quyền gửi nó theo các điều khoản này.
2. Bạn vẫn giữ bản quyền phần mình viết.
3. Bạn cấp cho chủ sở hữu CakCak quyền không độc quyền, vĩnh viễn, toàn cầu, miễn phí và không hủy ngang để sử dụng, sửa đổi, phân phối và cấp phép lại phần đóng góp theo bất kỳ giấy phép nào, kể cả giấy phép đóng nguồn.
4. Bạn cấp quyền tương tự với các bằng sáng chế của bạn mà phần đóng góp cần dùng.
5. Phần đóng góp trong repo này luôn được phát hành theo `GPL-3.0-or-later`.

Pull request không có câu đồng ý sẽ không được nhận. Không gửi mã lấy từ dự án khác nếu chưa ghi rõ nguồn và giấy phép.

## English

CakCak is released under `GPL-3.0-or-later`. The copyright owner also uses this code in closed-source products under a separate licence, so every contribution needs the agreement below.

Include this sentence in your pull request description: **"I agree to the contribution terms in CONTRIBUTING.md."** It means:

1. You wrote the contribution, or you have the right to submit it under these terms.
2. You keep the copyright in what you wrote.
3. You grant the CakCak copyright owner a non-exclusive, perpetual, worldwide, royalty-free, irrevocable right to use, modify, distribute and relicense the contribution under any licence, including closed-source licences.
4. You grant the same right for any of your patents that the contribution needs.
5. The contribution in this repository always stays available under `GPL-3.0-or-later`.

Pull requests without this sentence cannot be accepted. Do not submit code from another project without stating its source and licence.

## Trước khi gửi · Before you submit

```bash
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --release
```
