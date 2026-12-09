# cargo downloads the crates in %%build: the COPR project needs internet access enabled.
%global debug_package %{nil}

Name:           inkdown
Version:        0.1.8
Release:        1%{?dist}
Summary:        Lightweight Markdown viewer and editor for GNOME
License:        MIT
URL:            https://github.com/6im0n/Inkdown
Source0:        %{url}/archive/v%{version}/Inkdown-%{version}.tar.gz

BuildRequires:  cargo >= 1.95
BuildRequires:  gcc
BuildRequires:  pkgconfig(gtk4) >= 4.20
BuildRequires:  pkgconfig(libadwaita-1) >= 1.7
BuildRequires:  pkgconfig(gtksourceview-5)

%description
A fast Markdown viewer and editor for GNOME, written in Rust with GTK 4 and
libadwaita. It renders natively, with no browser engine.

%prep
%autosetup -n Inkdown-%{version}

%build
cargo build --release --locked

%install
install -Dsm755 target/release/inkdown -t %{buildroot}%{_bindir}
install -Dm644 assets/inkdown.desktop -t %{buildroot}%{_datadir}/applications
install -Dm644 assets/logo-128.png %{buildroot}%{_datadir}/icons/hicolor/128x128/apps/dev.inkdown.Inkdown.png

%files
%license LICENSE
%doc README.md CHANGELOG.md
%{_bindir}/inkdown
%{_datadir}/applications/inkdown.desktop
%{_datadir}/icons/hicolor/128x128/apps/dev.inkdown.Inkdown.png
