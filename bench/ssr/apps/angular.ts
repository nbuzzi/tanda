import { ChangeDetectionStrategy, Component, inject, InjectionToken, input } from "@angular/core";
import { bootstrapApplication, type BootstrapContext } from "@angular/platform-browser";
import { provideServerRendering, renderApplication } from "@angular/platform-server";

interface Product { id: number; name: string; about: string; price: string; stock: number; tags: string[] }
interface Data { title: string; nav: { text: string; href: string }[]; products: Product[] }
const ASKED = new InjectionToken<{ page: string; data: Data }>("the page that is asked for");

// Components sit on the elements themselves (`tr[row]`), so that the page has no elements that the others do not have.
@Component({
  selector: "span[badge]",
  changeDetection: ChangeDetectionStrategy.OnPush,
  host: { "[class]": "stock() === 0 ? 'badge out' : stock() < 10 ? 'badge low' : 'badge'" },
  template: `{{ stock() === 0 ? "Sold out" : stock() + " left" }}`,
})
class Badge { stock = input.required<number>(); }

@Component({
  selector: "article[card]",
  changeDetection: ChangeDetectionStrategy.OnPush,
  imports: [Badge],
  template: `<h2><a [attr.href]="'/products/' + product().id">{{ product().name }}</a></h2>
    <p class="about">{{ product().about }}</p>
    <p class="price"><strong>{{ product().price }}</strong><span badge [stock]="product().stock"></span></p>
    <ul class="tags">@for (tag of product().tags; track tag) {<li>{{ tag }}</li>}</ul>
    <button type="button" [disabled]="product().stock === 0">Add to cart</button>`,
})
class Card { product = input.required<Product>(); }

@Component({
  selector: "tr[row]",
  changeDetection: ChangeDetectionStrategy.OnPush,
  imports: [Badge],
  template: `<td>{{ product().id }}</td>
    <td><a [attr.href]="'/products/' + product().id">{{ product().name }}</a></td>
    <td>{{ product().price }}</td>
    <td><span badge [stock]="product().stock"></span></td>`,
})
class Row { product = input.required<Product>(); }

@Component({
  selector: "header[top]",
  changeDetection: ChangeDetectionStrategy.OnPush,
  template: `<h1>{{ title() }}</h1>
    <nav>@for (link of nav(); track link.href) {<a [attr.href]="link.href">{{ link.text }}</a>}</nav>`,
})
class Top { title = input.required<string>(); nav = input.required<Data["nav"]>(); }

@Component({
  selector: "app-root",
  changeDetection: ChangeDetectionStrategy.OnPush,
  imports: [Card, Row, Top],
  template: `<main [class]="page">
    <header top class="top" [title]="data.title" [nav]="data.nav"></header>
    @if (page === "shop") {
      <section class="grid">@for (product of data.products; track product.id) {<article card class="card" [id]="'p' + product.id" [product]="product"></article>}</section>
    } @else {
      <table>
        <thead><tr><th>Number</th><th>Name</th><th>Price</th><th>Stock</th></tr></thead>
        <tbody>@for (product of data.products; track product.id) {<tr row [id]="'p' + product.id" [product]="product"></tr>}</tbody>
      </table>
    }
    <footer><p>{{ data.products.length + " products" }}</p></footer>
  </main>`,
})
class Page {
  private asked = inject(ASKED);
  page = this.asked.page;
  data = this.asked.data;
}

const start = (context: BootstrapContext) => bootstrapApplication(Page, { providers: [provideServerRendering()] }, context);
const DOCUMENT = "<!DOCTYPE html><html><head></head><body><app-root></app-root></body></html>";

/** Angular only gives whole documents, so the shell is part of its time. It is a few bytes. */
export async function render(page: string, data: Data): Promise<string> {
  const all = await renderApplication(start, { document: DOCUMENT, url: "/", platformProviders: [{ provide: ASKED, useValue: { page, data } }] });
  return all.slice(all.indexOf(">", all.indexOf("<app-root")) + 1, all.lastIndexOf("</app-root>"));
}
