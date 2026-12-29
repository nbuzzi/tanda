drop table if exists comments;
drop table if exists marks;
drop table if exists posts;
create table posts (
  id bigint primary key, title text not null, body text not null, author text not null, views bigint not null,
  score double precision not null, published boolean not null, created text not null, parent bigint
);
create table comments (id bigint primary key, post bigint not null, text text not null);
create table marks (id bigint primary key, name text not null, value double precision not null);
