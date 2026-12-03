<p align="center"><img src="wagon-r.png" width="128" alt="Wagon R"></p>

<h1 align="center">Wagon R</h1>

<p align="center"><b>Local stack, zero drag.</b><br>
Bộ local web stack miễn phí, mã nguồn mở cho Windows: Apache, Nginx, PHP, MySQL, Redis, Mailpit, tự tạo tên miền <code>.test</code> và bật HTTPS một chạm.</p>

<p align="center"><a href="README.md">English</a></p>

## Tính năng

- **Cài bộ stack** một chạm: tải bản chính thức Apache, PHP, MySQL, Nginx, Redis, Mailpit về thư mục riêng. Không phụ thuộc phần mềm nào khác.
- **Chạy / Dừng / Khởi động lại** từng dịch vụ, **Chạy tất cả / Dừng tất cả**, từ cửa sổ hoặc khay hệ thống.
- **Đổi phiên bản PHP** (PHP chạy FastCGI dùng chung cho Apache và Nginx).
- **Virtual host tự động**: mỗi thư mục trong `www/` thành `<tên>.test`; đồng bộ file `hosts` một chạm.
- **HTTPS** bằng mkcert với CA riêng của Wagon R.
- **Phát hiện trùng port** (hiện tên tiến trình + PID).
- **Xem log** trực tiếp; **Mailpit** nhận mail từ `mail()` của PHP.
- **Nhập dữ liệu MySQL** từ stack khác (chỉ sao chép, không sửa bản gốc).
- **Khay hệ thống, tự khởi động** cùng Windows.
- **Sáng / tối, EN / VI** đổi một chạm.

## Bắt đầu nhanh

1. Mở Wagon R → **Cài bộ stack**.
2. Bấm **Chạy tất cả**.
3. Tạo thư mục trong `%USERPROFILE%\WagonR\www` (vd. `blog`), bấm **Nạp lại vhost** và **Đồng bộ hosts**.
4. Mở `http://blog.test`.

MySQL: `127.0.0.1:3306`, user `root`, không mật khẩu (chỉ dùng local).

## Đóng góp

Xem [CONTRIBUTING.md](CONTRIBUTING.md). Danh sách người đóng góp: [CONTRIBUTORS.md](CONTRIBUTORS.md).

## Ủng hộ

Wagon R miễn phí. Nếu thấy hữu ích, mời Leo ly cà phê: [Buy me a coffee](https://buymeacoffee.com/leotrinh) · [Momo](https://me.momo.vn/2pIou1iyFkuKtGT9TbIy) · Ứng dụng khác của Leo: [store.tinhtd.info](http://store.tinhtd.info)

## Giấy phép

[MIT](LICENSE) © [Leo](https://github.com/leotrinh)
