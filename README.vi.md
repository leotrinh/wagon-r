<p align="center"><img src="wagon-r.png" width="128" alt="Wagon R"></p>

<h1 align="center">Wagon R</h1>

<p align="center"><b>Local stack, zero drag.</b><br>
Bộ local web stack miễn phí, mã nguồn mở cho Windows: Apache, Nginx, PHP, MySQL, PostgreSQL, MongoDB, Redis, Mailpit, tự tạo tên miền <code>.wgt</code> và bật HTTPS một chạm. Có thêm Docker workspace (tuỳ chọn) để chạy container và compose mà không cần Docker Desktop.</p>

<p align="center"><a href="README.md">English</a></p>

## Tính năng

- **Module**: mặc định chỉ bật LAMP. Bật Docker (hoặc tắt LAMP) trong **Cài đặt → Module & Plugin**.
- **Cài bộ stack** một chạm: tải bản chính thức Apache, PHP, MySQL, Nginx, Redis, Mailpit về thư mục riêng. PostgreSQL, MongoDB tải thêm ở **Downloads**. Không phụ thuộc phần mềm nào khác.
- **Tổng quan**: trạng thái dịch vụ, RAM / CPU từng dịch vụ và của cả máy.
- **Chạy / Dừng / Khởi động lại** từng dịch vụ, **Chạy tất cả / Dừng tất cả**, từ cửa sổ hoặc khay hệ thống.
- **Đổi phiên bản PHP** (PHP chạy FastCGI dùng chung cho Apache và Nginx), bật/tắt và tự tìm extension (PECL, Xdebug, ionCube).
- **Tạo site**: PHP, HTML, WordPress, Laravel, kèm database; mở DB bằng Adminer.
- **Virtual host tự động**: mỗi thư mục trong `www/` thành `<tên>.wgt` (đổi đuôi trong **Cài đặt → Chung**); đồng bộ file `hosts` một chạm.
- **HTTPS** bằng mkcert với CA riêng của Wagon R.
- **Cloudflare Tunnel**: chia sẻ site ra internet.
- **Phát hiện trùng port** (tên tiến trình, PID, đường dẫn exe); **Công cụ → Cổng** liệt kê mọi port đang nghe.
- **Xem log** trực tiếp; **Mailpit** nhận mail từ `mail()` của PHP.
- **Nhập dữ liệu MySQL** (**Công cụ**): import trực tiếp từ Laragon / MySQL khác, hoặc chép thư mục data. Nguồn chỉ được đọc.
- **Ngôn ngữ (Runtimes)**: nhiều phiên bản Node.js và Python song song, dùng qua shim `.cmd` trong `<home>\bin\shims`.
- **Tự cập nhật**: kiểm tra bản mới trên GitHub khi mở app; **Giới thiệu → Kiểm tra cập nhật** bất cứ lúc nào.
- **Khay hệ thống, tự khởi động** cùng Windows.
- **Sáng / tối, EN / VI** đổi một chạm.

## Bắt đầu nhanh

1. Mở Wagon R → **Cài bộ stack**.
2. Bấm **Chạy tất cả**.
3. Bấm **+ Tạo site** ở **Sites** (hoặc tạo thư mục trong `<home>\www`, vd. `blog`, rồi bấm **Nạp lại vhost** và **Sửa hosts**).
4. Mở `http://blog.wgt`.

MySQL: `127.0.0.1:3306`, user `root`, không mật khẩu (chỉ dùng local).

## Docker workspace (tuỳ chọn)

Quản lý Docker không cần Docker Desktop: Wagon R nói chuyện với Docker Engine (`dockerd`) chạy trong một distro WSL 2, không mở port nào ra mạng.

**Cần có:** WSL 2 và một distro đã cài Docker Engine (vd. Ubuntu + [Docker Engine cho Ubuntu](https://docs.docker.com/engine/install/ubuntu/)). Wagon R không tự cài `dockerd`.

1. **Cài đặt → Module & Plugin** → bật **Docker**. Tab Docker hiện cạnh LAMP.
2. Mở một trang Docker bất kỳ → **Bật Docker ở đây** ở dòng distro của bạn. Wagon R bật distro và `dockerd`, rồi nhớ engine đó (`wsl:<distro>`). Engine có sẵn khác cũng dùng được: `npipe:<tên>` hoặc `tcp://host:port` ở **Engine → Địa chỉ engine**.
3. **Engine → Docker CLI + Compose** tải bản chính thức `docker` CLI, Compose, Buildx (có kiểm checksum) về `<home>\bin\docker-cli`. Chúng chạy trong distro; không cài gì vào distro.

Gồm:

- **Tổng quan**: engine, số container, project đang chạy, CPU / RAM / ổ đĩa.
- **Project** (kiểu Synology Container Manager): tạo từ file compose mới, file tải lên hoặc thư mục có sẵn (kèm `Dockerfile` nếu cần), sửa file, lưu & build lại, up / down. Project mới nằm ở `<home>\docker\<tên>`.
- **Containers / Images / Volumes / Networks**: chạy, dừng, log, thống kê, pull, run (port, thư mục, env, restart), xoá.
- **Terminal và Files**: chạy lệnh hoặc mở shell trong container; duyệt, xem, tải về, tải lên file.
- **Lệnh `docker` trong terminal Windows** (tuỳ chọn, trang **Engine**): shim `docker` / `docker-compose` trong `<home>\bin\shims` chuyển lệnh sang engine WSL. Nếu `docker.exe` khác (vd. Docker Desktop) đứng trước trong `PATH` thì bản đó vẫn được dùng.
- **Nhập từ Docker Desktop** (trang **Engine**): chép các named volume kèm nhãn compose sang engine WSL và kiểm tra từng bản chép. Dữ liệu Docker Desktop chỉ được đọc. Sau đó đăng ký lại từng project (**Project → Tạo → Thư mục có sẵn**, đúng tên project cũ) để compose dùng lại volume.

## Quyền riêng tư

Không telemetry, không quảng cáo. Wagon R chỉ lên mạng để tải những gì bạn yêu cầu (bản server, runtime, Docker CLI, image) và kiểm tra bản Wagon R mới trên GitHub khi mở app.

## Đóng góp

Xem [CONTRIBUTING.md](CONTRIBUTING.md). Danh sách người đóng góp: [CONTRIBUTORS.md](CONTRIBUTORS.md).

## Ủng hộ

Wagon R miễn phí. Nếu thấy hữu ích, mời Leo ly cà phê: [Buy me a coffee](https://buymeacoffee.com/leotrinh) · [Momo](https://me.momo.vn/2pIou1iyFkuKtGT9TbIy) · Ứng dụng khác của Leo: [store.tinhtd.info](http://store.tinhtd.info)

## Giấy phép

[MIT](LICENSE) © [Leo](https://github.com/leotrinh)
